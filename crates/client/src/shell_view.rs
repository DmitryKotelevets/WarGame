//! Снаряды на экране: яркая чёрточка на каждый снаряд в полёте.
//!
//! Чёрточки рисуются отладочными линиями прямо из `World::shells`, каждый
//! кадр заново. Сущностей Bevy у снарядов нет: они живут доли секунды,
//! и следить за их появлением и гибелью незачем. Настоящий вид выстрела
//! это веха 16.
//!
//! Между тиками снаряд движется плавно, как юниты (`unit_view`): картинка
//! отстаёт от мира не больше чем на тик. Прошлую позицию помнить не нужно,
//! это нынешняя минус шаг за тик.
//!
//! Чёрточка тянется вперёд от снаряда на его путь за тик. Назад нельзя:
//! в начале полёта она торчала бы из кормы танка. А ещё попавший снаряд
//! исчезает из мира, не дойдя до врага до одного шага, и линия вперёд
//! закрывает этот промежуток.
//!
//! Навесной снаряд (`Shell::lob`) летит по дуге. Дуга только рисуется: чем
//! дальше летит, тем она выше, а в конце чёрточка упирается в место взрыва.
//!
//! Высоты у полёта в симуляции нет, поэтому прямой снаряд идёт над землёй
//! на высоте центра юнита и на холме повторяет рельеф.

use bevy::prelude::*;
use sim::lobbed::Lob;
use sim::map::Map;
use sim::shell::Shell;

use crate::simulation::SimWorld;
use crate::unit_view::{fixed_to_f32, standing_position};

/// Цвет: светло-жёлтый, почти белый.
const SHELL_COLOR: Color = Color::srgb(1.0, 0.95, 0.6);

/// Наименьшая длина чёрточки, метры: у медленного снаряда путь за тик
/// короткий, и его было бы не видно.
const MIN_LENGTH: f32 = 2.0;

/// Толщина чёрточки в пикселях. У остальных линий она 2.
const LINE_WIDTH: f32 = 6.0;

/// Высота дуги навесного снаряда как доля от длины полёта.
const ARC_HEIGHT: f32 = 0.25;

/// Отдельная группа линий Bevy: толщина задаётся на всю группу, а кольца
/// выделения и пути должны остаться тонкими.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct ShellGizmos;

/// Настройки группы `ShellGizmos` для `main.rs`.
pub fn line_config() -> GizmoConfig {
    GizmoConfig {
        line: GizmoLineConfig {
            width: LINE_WIDTH,
            ..default()
        },
        ..default()
    }
}

/// Хвост и голова чёрточки. `fraction` это прошедшая часть тика, от 0 до 1.
fn shell_line(map: &Map, shell: &Shell, fraction: f32) -> (Vec3, Vec3) {
    let previous = standing_position(map, shell.position - shell.step);
    let current = standing_position(map, shell.position);
    let step = current - previous;
    let tail = previous.lerp(current, fraction);
    let head = tail + step.normalize_or_zero() * step.length().max(MIN_LENGTH);
    (tail, head)
}

/// Хвост и голова чёрточки навесного снаряда: где он сейчас и где будет
/// через тик.
fn lobbed_line(map: &Map, shell: &Shell, lob: &Lob, fraction: f32) -> (Vec3, Vec3) {
    // Сколько тиков снаряд летел до прошлой позиции.
    let flown = (lob.flight_ticks - shell.ticks_left) as f32 - 1.0 + fraction;
    let tail = arc_point(map, shell, lob, flown);
    (tail, arc_point(map, shell, lob, flown + 1.0))
}

/// Точка дуги через `flown` тиков после выстрела.
fn arc_point(map: &Map, shell: &Shell, lob: &Lob, flown: f32) -> Vec3 {
    let current = standing_position(map, shell.position);
    let previous = standing_position(map, shell.position - shell.step);
    let ticks_from_current = flown - (lob.flight_ticks - shell.ticks_left) as f32;
    let on_the_line = current + (current - previous) * ticks_from_current;

    let flight_ticks = lob.flight_ticks as f32;
    let length = fixed_to_f32(shell.step.length()) * flight_ticks;
    // Парабола: ноль в начале и в конце полёта, единица посередине.
    let progress = flown / flight_ticks;
    let height = 4.0 * progress * (1.0 - progress);
    on_the_line + Vec3::Y * height * length * ARC_HEIGHT
}

/// Рисует снаряды. Работает каждый кадр.
pub fn draw(
    sim_world: Res<SimWorld>,
    fixed_time: Res<Time<Fixed>>,
    mut gizmos: Gizmos<ShellGizmos>,
) {
    // Больше 1 бывает на паузе, см. `unit_view::interpolate`.
    let fraction = fixed_time.overstep_fraction().min(1.0);
    for shell in &sim_world.world.shells {
        let map = &sim_world.world.map;
        let (tail, head) = match &shell.lob {
            Some(lob) => lobbed_line(map, shell, lob, fraction),
            None => shell_line(map, shell, fraction),
        };
        gizmos.line(tail, head, SHELL_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::unit::Side;
    use sim::vec2::Vec2Fixed;

    #[test]
    fn lobbed_shell_rises_and_lands_where_it_explodes() {
        // Летит 40 м от (10, 10) за 10 тиков, высота дуги 10 м.
        let lob = Lob {
            blast_radius: sim::fixed::Fixed::from_int(5),
            flight_ticks: 10,
        };
        let shell_after = |ticks: i32| Shell {
            position: Vec2Fixed::from_ints(10 + 4 * ticks, 10),
            step: Vec2Fixed::from_ints(4, 0),
            side: Side::First,
            ticks_left: 10 - ticks.unsigned_abs(),
            damage: 60,
            penetration: 0,
            shooter: sim::unit::UnitId {
                index: 0,
                generation: 0,
            },
            lob: Some(lob),
        };
        let map = Map::new(32, 16);
        let close = |a: Vec3, b: Vec3| (a - b).length() < 0.001;

        // Первый тик: хвост ещё у ствола.
        let (tail, _) = lobbed_line(&map, &shell_after(1), &lob, 0.0);
        assert!(close(tail, Vec3::new(10.0, 1.0, -10.0)), "{tail}");
        // Середина полёта это верх дуги.
        let (tail, _) = lobbed_line(&map, &shell_after(5), &lob, 1.0);
        assert!(close(tail, Vec3::new(30.0, 11.0, -10.0)), "{tail}");
        // Последний тик перед взрывом: голова уже на месте падения.
        let (_, head) = lobbed_line(&map, &shell_after(9), &lob, 1.0);
        assert!(close(head, Vec3::new(50.0, 1.0, -10.0)), "{head}");
    }

    #[test]
    fn line_moves_between_ticks_and_reaches_one_step_ahead() {
        let mut shell = Shell {
            position: Vec2Fixed::from_ints(14, 10),
            step: Vec2Fixed::from_ints(4, 0),
            side: Side::First,
            ticks_left: 3,
            damage: 60,
            penetration: 0,
            shooter: sim::unit::UnitId {
                index: 0,
                generation: 0,
            },
            lob: None,
        };
        let map = Map::new(16, 16);
        // Ось y симуляции это -z, центр юнита на высоте 1 м.
        for (fraction, tail_x) in [(0.0, 10.0), (0.5, 12.0), (1.0, 14.0)] {
            let (tail, head) = shell_line(&map, &shell, fraction);
            assert_eq!(tail, Vec3::new(tail_x, 1.0, -10.0));
            assert_eq!(head, Vec3::new(tail_x + 4.0, 1.0, -10.0));
        }

        // Медленный снаряд: линия не короче `MIN_LENGTH`.
        shell.step = Vec2Fixed::from_ints(1, 0);
        let (tail, head) = shell_line(&map, &shell, 1.0);
        assert_eq!(head - tail, Vec3::new(MIN_LENGTH, 0.0, 0.0));
    }
}
