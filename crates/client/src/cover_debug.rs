//! Отладочный слой укрытия: с каких сторон отряд укрыт и насколько.
//! Включается клавишей `K` (`debug_draw.rs`).
//!
//! Вокруг стоящего отряда кольцо на земле. Кусок кольца отвечает за выстрел
//! с той стороны, где он нарисован. Его цвет даёт `sim::cover`, своего угла
//! в 60° здесь нет: изменится правило, изменится и картинка. Вокруг едущих
//! и машин кольца нет: укрытие на них не действует.
//!
//! Такое же кольцо поменьше стоит в клетке под курсором и показывает,
//! как был бы укрыт отряд в ней. Так видно хорошие места, не гоняя туда
//! отряд.
//!
//! Кольца видны у выделенных, а если никто не выделен, то у всех, как
//! в `combat_debug.rs`.

use bevy::prelude::*;
use sim::cover::{Cover, cover_at, unit_cover};
use sim::enemy_hold::is_standing;
use sim::map::{CellCoord, Map};
use sim::unit::Unit;
use sim::vec2::Vec2Fixed;
use sim::world::World as SimState;
use std::f32::consts::TAU;

use crate::combat_debug::is_shown;
use crate::cursor::CursorGround;
use crate::debug_draw::{DebugDraw, lifted_point};
use crate::orders::{f32_to_fixed, sim_point};
use crate::selection::Selection;
use crate::simulation::SimWorld;
use crate::unit_view::{UnitView, fixed_to_f32};

/// Цвета укрытия: синий тяжёлое, голубой лёгкое, серый открыто.
const HEAVY_COLOR: Color = Color::srgb(0.15, 0.35, 1.0);
const LIGHT_COLOR: Color = Color::srgb(0.4, 0.95, 1.0);
const OPEN_COLOR: Color = Color::srgba(0.7, 0.7, 0.7, 0.5);

/// Радиус кольца вокруг отряда, метры. Больше кольца выделения (1,6 м).
const UNIT_RING_RADIUS: f32 = 2.2;

/// Радиус кольца в клетке под курсором: чуть меньше половины клетки.
const CELL_RING_RADIUS: f32 = 0.9;

/// Из скольких отрезков кольцо. По 15° на отрезок: граница укрытия в 60°
/// от направления на стенку приходится на стык отрезков.
const RING_PIECES: u32 = 24;

/// Толщина линий в пикселях. У обычных отладочных линий 2.
const LINE_WIDTH: f32 = 4.0;

/// Отдельная группа линий Bevy: своя толщина, и рисуются они поверх всего.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct CoverGizmos;

/// Настройки группы `CoverGizmos` для `main.rs`.
pub fn line_config() -> GizmoConfig {
    GizmoConfig {
        line: GizmoLineConfig {
            width: LINE_WIDTH,
            ..default()
        },
        // -1 это «впереди всего». Отряд стоит вплотную к стенке, и дуга
        // с её стороны, самая важная, иначе скрылась бы внутри стенки.
        depth_bias: -1.0,
        ..default()
    }
}

/// Отрезок кольца.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Line {
    from: Vec3,
    to: Vec3,
    color: Color,
}

fn cover_color(cover: Cover) -> Color {
    match cover {
        Cover::None => OPEN_COLOR,
        Cover::Light => LIGHT_COLOR,
        Cover::Heavy => HEAVY_COLOR,
    }
}

/// Кольцо с центром в точке Bevy (`centre.x`, `centre.z`). `cover_from`
/// отвечает, какое укрытие от летящего вдоль данного направления.
fn cover_ring(
    map: &Map,
    centre: Vec3,
    radius: f32,
    cover_from: impl Fn(Vec2Fixed) -> Cover,
) -> Vec<Line> {
    // Ось y симуляции это -z Bevy (решение № 31).
    let point_at = |angle: f32| {
        lifted_point(
            map,
            centre.x + radius * angle.cos(),
            centre.z - radius * angle.sin(),
        )
    };
    let mut lines = Vec::new();
    for piece in 0..RING_PIECES {
        let start = TAU * piece as f32 / RING_PIECES as f32;
        let end = TAU * (piece + 1) as f32 / RING_PIECES as f32;
        // Выстрел со стороны этого куска летит к центру кольца.
        let middle = (start + end) / 2.0;
        let flight = Vec2Fixed::new(f32_to_fixed(-middle.cos()), f32_to_fixed(-middle.sin()));
        lines.push(Line {
            from: point_at(start),
            to: point_at(end),
            color: cover_color(cover_from(flight)),
        });
    }
    lines
}

/// Может ли укрытие сейчас действовать на юнит: это отряд, и он стоит.
/// Иначе кольцо было бы серым и читалось как «плохое место».
fn can_take_cover(world: &SimState, unit: &Unit) -> bool {
    world.game_data.unit_stats(unit.kind).squad.is_some() && is_standing(unit)
}

/// Клетка под точкой земли, если отряд может в ней стоять.
fn cell_to_show(map: &Map, ground: Vec3) -> Option<CellCoord> {
    let cell = map.cell_at(sim_point(ground))?;
    if map.is_passable(cell) {
        Some(cell)
    } else {
        None
    }
}

/// Рисует кольца, если слой включён. Работает каждый кадр после
/// `unit_view::interpolate` и `cursor::track`.
pub fn draw(
    debug_draw: Res<DebugDraw>,
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
    cursor_ground: Res<CursorGround>,
    views: Query<(&UnitView, &Transform)>,
    mut gizmos: Gizmos<CoverGizmos>,
) {
    if !debug_draw.cover {
        return;
    }
    let world = &sim_world.world;
    let map = &world.map;
    let mut lines = Vec::new();

    for (view, transform) in &views {
        if !is_shown(&selection.units, view.id) {
            continue;
        }
        let unit = match world.units.get(view.id) {
            Some(unit) => unit,
            // Формы погибших убирает `unit_shapes::remove_dead` сразу
            // после шага мира.
            None => panic!("cover_debug::draw: {:?} is not in the world", view.id),
        };
        if can_take_cover(world, unit) {
            let cover_from = |flight| unit_cover(world, unit, flight);
            let centre = transform.translation;
            lines.extend(cover_ring(map, centre, UNIT_RING_RADIUS, cover_from));
        }
    }

    if let Some(ground) = cursor_ground.point
        && let Some(cell) = cell_to_show(map, ground)
    {
        let middle = map.cell_center(cell);
        let centre = Vec3::new(fixed_to_f32(middle.x), 0.0, -fixed_to_f32(middle.y));
        let cover_from = |flight| cover_at(map, cell, flight);
        lines.extend(cover_ring(map, centre, CELL_RING_RADIUS, cover_from));
    }

    for line in lines {
        gizmos.line(line.from, line.to, line.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::command::Command;
    use sim::game_data::GameData;
    use sim::map::CellObject;
    use sim::unit::{Side, UnitKind};

    /// Карта 8 на 8: стенка это клетка (3, 4), кусты (6, 6).
    fn test_map() -> Map {
        let mut map = Map::new(8, 8);
        map.set_object(CellCoord { x: 3, y: 4 }, CellObject::LowWall);
        map.set_object(CellCoord { x: 6, y: 6 }, CellObject::Bushes);
        map
    }

    fn ring_of_cell(x: u32, y: u32) -> Vec<Line> {
        let map = test_map();
        let cover_from = |flight| cover_at(&map, CellCoord { x, y }, flight);
        cover_ring(&map, Vec3::ZERO, 1.0, cover_from)
    }

    #[test]
    fn arc_towards_the_wall_is_heavy_and_the_rest_is_open() {
        // Клетка под стенкой: стенка на +y симуляции, это -z Bevy.
        let ring = ring_of_cell(3, 3);
        assert_eq!(ring.len(), 24);
        for line in &ring {
            let middle = (line.from + line.to) / 2.0;
            // 60° в обе стороны от -z: там z меньше минус половины радиуса.
            let expected = if middle.z < -0.5 {
                HEAVY_COLOR
            } else {
                OPEN_COLOR
            };
            assert_eq!(line.color, expected, "{middle:?}");
        }
        let heavy = ring.iter().filter(|line| line.color == HEAVY_COLOR);
        assert_eq!(heavy.count(), 8);

        // Клетка слева от стенки: стенка на +x, эта ось у Bevy та же.
        for line in ring_of_cell(2, 4) {
            let middle = (line.from + line.to) / 2.0;
            assert_eq!(line.color == HEAVY_COLOR, middle.x > 0.5, "{middle:?}");
        }
    }

    #[test]
    fn ring_in_bushes_is_light_and_in_the_field_open() {
        for line in ring_of_cell(6, 6) {
            assert_eq!(line.color, LIGHT_COLOR);
        }
        for line in ring_of_cell(1, 1) {
            assert_eq!(line.color, OPEN_COLOR);
        }
    }

    #[test]
    fn cell_under_the_cursor_is_shown_only_where_a_squad_can_stand() {
        let map = test_map();
        // Клетка (3, 3) это x от 6 до 8 и y от 6 до 8.
        assert_eq!(
            cell_to_show(&map, Vec3::new(6.5, 0.0, -7.5)),
            Some(CellCoord { x: 3, y: 3 })
        );
        // Стенка и точка за краем карты.
        assert_eq!(cell_to_show(&map, Vec3::new(7.0, 0.0, -9.0)), None);
        assert_eq!(cell_to_show(&map, Vec3::new(-1.0, 0.0, -1.0)), None);
    }

    #[test]
    fn only_standing_squads_have_a_ring() {
        let mut world = SimState::with_data(1, Map::new(32, 32), GameData::reference());
        let start = Vec2Fixed::from_ints(20, 20);
        let squad = world.create_unit(start, UnitKind::Infantry, Side::First);
        let tank = world.create_unit(Vec2Fixed::from_ints(40, 40), UnitKind::Vehicle, Side::First);
        let has_ring = |world: &SimState, id| {
            let unit = world.units.get(id).expect("created");
            can_take_cover(world, unit)
        };
        assert!(has_ring(&world, squad));
        assert!(!has_ring(&world, tank));

        let order = Command::MoveTo {
            unit: squad,
            target: Vec2Fixed::from_ints(50, 20),
        };
        world.commands.schedule(world.tick, order);
        for _ in 0..5 {
            world.step();
        }
        assert!(!has_ring(&world, squad));
    }
}
