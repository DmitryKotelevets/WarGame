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
//! Высоты у полёта в симуляции нет, поэтому снаряд идёт над землёй
//! на высоте центра юнита и на холме повторяет рельеф.

use bevy::prelude::*;
use sim::map::Map;
use sim::shell::Shell;

use crate::simulation::SimWorld;
use crate::unit_view::standing_position;

/// Цвет: светло-жёлтый, почти белый.
const SHELL_COLOR: Color = Color::srgb(1.0, 0.95, 0.6);

/// Наименьшая длина чёрточки, метры: у медленного снаряда путь за тик
/// короткий, и его было бы не видно.
const MIN_LENGTH: f32 = 2.0;

/// Толщина чёрточки в пикселях. У остальных линий она 2.
const LINE_WIDTH: f32 = 6.0;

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

/// Рисует снаряды. Работает каждый кадр.
pub fn draw(
    sim_world: Res<SimWorld>,
    fixed_time: Res<Time<Fixed>>,
    mut gizmos: Gizmos<ShellGizmos>,
) {
    // Больше 1 бывает на паузе, см. `unit_view::interpolate`.
    let fraction = fixed_time.overstep_fraction().min(1.0);
    for shell in &sim_world.world.shells {
        let (tail, head) = shell_line(&sim_world.world.map, shell, fraction);
        gizmos.line(tail, head, SHELL_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::unit::Side;
    use sim::vec2::Vec2Fixed;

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
