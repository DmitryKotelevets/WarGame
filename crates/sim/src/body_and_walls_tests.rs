//! Тесты правила «корпус не заходит в стену» на целом мире.
//!
//! За правило отвечают сразу несколько модулей: точка приказа
//! (`command.rs`), места строя (`formation.rs`), столкновения, движение
//! и путь. Каждый по отдельности правило не обеспечивает, поэтому
//! проверка собрана здесь. В программу модуль не попадает.

use crate::command::Command;
use crate::fixed::Fixed;
use crate::formation::formation_points;
use crate::map::{CellCoord, Map};
use crate::test_maps::{map_from, random_map};
use crate::unit::{UNIT_RADIUS, Unit, UnitId, UnitKind};
use crate::unit_path::path_for_unit;
use crate::vec2::Vec2Fixed;
use crate::wall_push::{push_out_of_walls, wall_overlap};
use crate::wide_way::is_wide_way_clear;
use crate::world::World;
use proptest::prelude::*;

/// Точка с координатами в восьмых единицы.
fn eighths(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::new(Fixed::from_ratio(x, 8), Fixed::from_ratio(y, 8))
}

/// Карта 16 на 8 клеток, нижний ряд (y от 0 до 2) это стена.
fn map_with_a_floor_wall() -> Map {
    map_from(&[
        "................",
        "................",
        "................",
        "................",
        "................",
        "................",
        "................",
        "################",
    ])
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

/// Заход корпуса в стену не больше допуска касания, 1/64 единицы.
fn is_body_free(world: &World, id: UnitId) -> bool {
    wall_overlap(&world.map, unit(world, id).position, UNIT_RADIUS) <= Fixed::from_ratio(1, 64)
}

fn order_move(world: &mut World, id: UnitId, target: Vec2Fixed) {
    world.schedule_command(world.tick, Command::MoveTo { unit: id, target });
}

#[test]
fn order_next_to_a_wall_ends_where_the_body_fits() {
    let mut world = World::new(0, map_with_a_floor_wall());
    let id = world.units.spawn(Vec2Fixed::from_ints(5, 9));
    // До стены 1/8: корпус отодвигается от неё до y = 3.
    order_move(&mut world, id, eighths(80, 17));
    for _ in 0..200 {
        world.step();
        assert!(is_body_free(&world, id));
    }
    assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(10, 3));
    assert!(unit(&world, id).path.is_empty());
}

#[test]
fn order_into_an_inner_corner_moves_away_from_both_walls() {
    // Стены снизу (y до 2) и слева (x до 2).
    let mut world = World::new(0, map_from(&["#.....", "#.....", "#.....", "######"]));
    let id = world.units.spawn(Vec2Fixed::from_ints(9, 6));
    order_move(&mut world, id, eighths(17, 18));
    for _ in 0..200 {
        world.step();
    }
    assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(3, 3));
}

#[test]
fn formation_places_near_a_wall_have_room_for_the_body() {
    let map = map_with_a_floor_wall();
    // Нижний ряд строя стоял бы на y = 2,75 и 2,25, вплотную к стене
    // (она до y = 2). Отодвинуть его можно только до y = 3. В первом
    // случае до центра строя остаётся 2,25, места хватает; во втором
    // 1,75, корпуса налезли бы друг на друга, и место не берётся.
    for (target_y, is_lower_row_used) in [(42, true), (38, false)] {
        let places = formation_points(&map, eighths(128, target_y), 9);
        assert_eq!(places.len(), 9);
        for (index, place) in places.iter().enumerate() {
            assert_eq!(
                push_out_of_walls(&map, *place, UNIT_RADIUS),
                *place,
                "корпус в {place:?} задевает стену"
            );
            for other in &places[index + 1..] {
                assert!((*place - *other).length() >= Fixed::from_int(2));
            }
        }
        assert_eq!(
            places.contains(&Vec2Fixed::from_ints(16, 3)),
            is_lower_row_used
        );
    }
}

#[test]
fn neighbour_pushes_the_body_to_the_wall_but_not_into_it() {
    let mut world = World::new(0, map_with_a_floor_wall());
    // До стены 1/8 сверх радиуса, сосед сверху толкает вниз на 1/2.
    let pushed = world.units.spawn(eighths(80, 25));
    world.units.spawn(eighths(80, 33));
    world.step();
    assert_eq!(unit(&world, pushed).position, eighths(80, 24));
}

#[test]
fn turn_that_drives_the_body_into_a_wall_is_replaced_by_the_straight_step() {
    let mut world = World::new(0, map_with_a_floor_wall());
    // Юнит едет вдоль стены, касаясь её. Помеха ровно на линии: объезд
    // вправо не ведёт в стену центр, но ведёт корпус.
    let mover = world.units.spawn(Vec2Fixed::from_ints(10, 3));
    world.units.spawn(Vec2Fixed::from_ints(13, 3));
    world
        .units
        .get_mut(mover)
        .expect("юнит создан")
        .drive_along(vec![Vec2Fixed::from_ints(26, 3)]);
    world.step();
    // Прямой шаг в 1/4, а не короткий шаг скольжением вдоль стены.
    assert_eq!(unit(&world, mover).position, eighths(82, 24));
}

#[test]
fn turning_point_stays_while_the_next_way_is_too_close_to_a_corner() {
    // Стена это клетка (1, 1): x и y от 2 до 4.
    let mut world = World::new(0, map_from(&["....", ".#..", "...."]));
    let turn = Vec2Fixed::from_ints(1, 5);
    // Прямая из (x, 1) в (1, 5) при x = 2 проходит в 1/4 от угла (2, 2),
    // при x = 1,25 дальше 1/2. Обе не задевают стену как тонкие.
    for (x, is_skipped) in [(16, false), (10, true)] {
        let id = world.units.spawn(eighths(x, 8));
        world
            .units
            .get_mut(id)
            .expect("юнит создан")
            .drive_along(vec![
                Vec2Fixed::from_ints(1, 1),
                turn,
                Vec2Fixed::from_ints(5, 5),
            ]);
        world.step();
        assert_eq!(unit(&world, id).path[0] == turn, is_skipped, "x = {x}/8");
        world.units.mark_for_removal(id);
        world.step();
    }
}

proptest! {
    /// Каждый отрезок пути шириной в корпус: юнит, которого никто
    /// не толкает, проедет по нему, не задев стен.
    #[test]
    fn every_leg_of_a_path_has_room_for_the_body(
        size_x in 1u32..=12,
        size_y in 1u32..=12,
        walls in prop::collection::vec(0u8..10, 144),
        (from_x, from_y) in (0u32..12, 0u32..12),
        (target_x, target_y) in (0i32..1000, 0i32..1000),
    ) {
        let map = random_map(size_x, size_y, &walls);
        let from_cell = CellCoord { x: from_x % size_x, y: from_y % size_y };
        prop_assume!(map.is_passable(from_cell));
        let target = eighths(
            target_x % (16 * size_x as i32),
            target_y % (16 * size_y as i32),
        );
        let goal = push_out_of_walls(&map, target, UNIT_RADIUS);

        let mut previous = map.cell_center(from_cell);
        if let Some(path) = path_for_unit(&map, previous, goal) {
            for point in path {
                prop_assert!(
                    is_wide_way_clear(&map, previous, point, UNIT_RADIUS),
                    "корпус не проедет из {:?} в {:?}", previous, point
                );
                previous = point;
            }
        }
    }

    /// Одиночный юнит обоих видов доезжает до точки приказа (отодвинутой
    /// от стен), и ни в одном тике его корпус не заходит в стену.
    #[test]
    fn lone_unit_arrives_and_its_body_never_enters_a_wall(
        size_x in 1u32..=12,
        size_y in 1u32..=12,
        walls in prop::collection::vec(0u8..10, 144),
        is_vehicle in any::<bool>(),
        // Точки в восьмых единицы; остаток от деления кладёт их в карту.
        (from_x, from_y) in (0i32..1000, 0i32..1000),
        (target_x, target_y) in (0i32..1000, 0i32..1000),
    ) {
        let map = random_map(size_x, size_y, &walls);
        let on_map = |x: i32, y: i32| eighths(x % (16 * size_x as i32), y % (16 * size_y as i32));
        let from = on_map(from_x, from_y);
        let target = on_map(target_x, target_y);
        prop_assume!(map.is_passable(map.cell_at(from).expect("точка на карте")));
        let goal = push_out_of_walls(&map, target, UNIT_RADIUS);
        prop_assume!(path_for_unit(&map, from, goal).is_some());

        let kind = if is_vehicle { UnitKind::Vehicle } else { UnitKind::Infantry };
        let mut world = World::new(0, map);
        let id = world.units.spawn_kind(from, kind);
        order_move(&mut world, id, target);
        // Путь не длиннее 144 клеток по 3 метра, шаг до 1/4 метра.
        for _ in 0..3000 {
            world.step();
            prop_assert!(is_body_free(&world, id), "корпус в стене: {:?}", unit(&world, id).position);
            if unit(&world, id).position == goal && unit(&world, id).path.is_empty() {
                break;
            }
        }
        prop_assert_eq!(unit(&world, id).position, goal);
    }
}
