//! Тесты укрытия: стороны и углы, что укрывает, кого укрывает, дамп.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::command::Command;
use crate::cover::{Cover, cover_at, unit_cover};
use crate::damage::apply_damage;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::map::{CellCoord, CellObject, Map};
use crate::test_maps::map_from;
use crate::unit::{Side, Unit, UnitId, UnitKind};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::world_dump::unit_dump;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn cell(x: u32, y: u32) -> CellCoord {
    CellCoord { x, y }
}

/// Вектор в тысячных долях единицы.
fn thousandths(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::new(Fixed::from_ratio(x, 1000), Fixed::from_ratio(y, 1000))
}

/// Поворот на 90° против часовой стрелки.
fn turned(vector: Vec2Fixed) -> Vec2Fixed {
    Vec2Fixed::new(Fixed::ZERO - vector.y, vector.x)
}

/// Карта, повёрнутая на 90° против часовой стрелки. Только квадратная.
fn turned_map(map: &Map) -> Map {
    let size = map.size_x();
    assert_eq!(size, map.size_y());
    let mut result = Map::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let from = cell(x, y);
            let to = cell(size - 1 - y, x);
            result.set_object(to, map.object(from));
            result.set_passable(to, map.is_passable(from));
        }
    }
    result
}

/// Укрытие клетки от выстрелов с +x, −x, +y и −y, в этом порядке.
fn from_four_sides(map: &Map, place: CellCoord) -> [Cover; 4] {
    // Выстрел с +x летит в сторону −x.
    [point(-1, 0), point(1, 0), point(0, -1), point(0, 1)]
        .map(|flight| cover_at(map, place, flight))
}

const OPEN: [Cover; 4] = [Cover::None; 4];

// --- Сторона и угол ---

#[test]
fn wall_covers_up_to_sixty_degrees_from_its_side() {
    let mut map = map_from(&[".....", ".=...", ".....", ".....", "....."]);
    // Клетка под стенкой: стенка со стороны +y.
    let mut place = cell(1, 2);
    let half = Fixed::from_ratio(1, 2);
    let least = Fixed::from_raw(1);
    // Полёт и ответ. Летит сверху, значит y полёта отрицательный.
    let mut shots = vec![
        (point(0, -1), Cover::Heavy),
        (thousandths(600, -800), Cover::Heavy),
        (thousandths(-600, -800), Cover::Heavy),
        // Ровно 60°, и на самую малость дальше.
        (Vec2Fixed::new(half, Fixed::ZERO - half), Cover::Heavy),
        (Vec2Fixed::new(half, least - half), Cover::None),
        (thousandths(-800, -600), Cover::Heavy),
        (thousandths(917, -400), Cover::None),
        (thousandths(-917, -400), Cover::None),
        // Сбоку и сзади.
        (point(1, 0), Cover::None),
        (point(-1, 0), Cover::None),
        (point(0, 1), Cover::None),
        (thousandths(600, 800), Cover::None),
    ];
    for quarter in 0..4 {
        for (flight, expected) in &shots {
            assert_eq!(
                cover_at(&map, place, *flight),
                *expected,
                "поворот {quarter}, полёт {flight:?}"
            );
        }
        map = turned_map(&map);
        place = cell(4 - place.y, place.x);
        for shot in &mut shots {
            shot.0 = turned(shot.0);
        }
    }
}

// --- Что укрывает ---

#[test]
fn high_wall_and_low_wall_cover_the_same() {
    for rows in [["...", ".#.", "...", "..."], ["...", ".=.", "...", "..."]] {
        let map = map_from(&rows);
        let heavy_above = [Cover::None, Cover::None, Cover::Heavy, Cover::None];
        assert_eq!(from_four_sides(&map, cell(1, 1)), heavy_above, "{rows:?}");
    }
}

#[test]
fn diagonal_neighbours_distant_walls_and_the_map_edge_do_not_cover() {
    let diagonal = map_from(&["#.=", "...", "=.#"]);
    assert_eq!(from_four_sides(&diagonal, cell(1, 1)), OPEN);
    // Стенка через клетку.
    let distant = map_from(&["=", ".", "."]);
    assert_eq!(from_four_sides(&distant, cell(0, 0)), OPEN);
    // Клетка, у которой со всех сторон край карты.
    assert_eq!(from_four_sides(&Map::new(1, 1), cell(0, 0)), OPEN);
}

#[test]
fn flank_of_a_long_wall_stays_open() {
    let map = map_from(&["=====", "....."]);
    assert_eq!(
        from_four_sides(&map, cell(2, 0)),
        [Cover::None, Cover::None, Cover::Heavy, Cover::None]
    );
}

#[test]
fn corner_of_two_walls_covers_from_both() {
    let map = map_from(&[".#.", "..=", "..."]);
    assert_eq!(
        from_four_sides(&map, cell(1, 1)),
        [Cover::Heavy, Cover::None, Cover::Heavy, Cover::None]
    );
}

#[test]
fn bushes_cover_lightly_from_everywhere_but_only_inside() {
    let map = map_from(&["...", ".*.", "..."]);
    assert_eq!(from_four_sides(&map, cell(1, 1)), [Cover::Light; 4]);
    assert_eq!(from_four_sides(&map, cell(1, 0)), OPEN);
}

#[test]
fn bushes_at_a_wall_take_the_better_cover() {
    let map = map_from(&["=", "*", "."]);
    assert_eq!(
        from_four_sides(&map, cell(0, 1)),
        [Cover::Light, Cover::Light, Cover::Heavy, Cover::Light]
    );
}

proptest! {
    /// Правило не выделяет ни одной стороны света: повернём карту вместе
    /// с выстрелом, и ответ останется прежним.
    #[test]
    fn answer_does_not_depend_on_the_sides_of_the_world(
        numbers in prop::collection::vec(0u8..10, 25),
        x in 0u32..5, y in 0u32..5,
        flight_x in -1000i32..=1000, flight_y in -1000i32..=1000,
    ) {
        let mut map = Map::new(5, 5);
        for (index, number) in numbers.iter().enumerate() {
            let place = cell(index as u32 % 5, index as u32 / 5);
            match number {
                0 | 1 => map.set_passable(place, false),
                2 | 3 => map.set_object(place, CellObject::LowWall),
                4 | 5 => map.set_object(place, CellObject::Bushes),
                _ => {}
            }
        }
        if let Some(flight) = thousandths(flight_x, flight_y).normalize() {
            prop_assert_eq!(
                cover_at(&map, cell(x, y), flight),
                cover_at(&turned_map(&map), cell(4 - y, x), turned(flight))
            );
        }
    }
}

// --- Кого укрывает ---

/// Мир 128 на 128: стенка это клетка (10, 11), то есть y от 22 до 24.
fn world_with_a_wall() -> World {
    let mut map = Map::new(64, 64);
    map.set_object(cell(10, 11), CellObject::LowWall);
    World::with_data(1, map, GameData::reference())
}

fn unit_of(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит есть")
}

#[test]
fn only_a_standing_squad_is_covered() {
    let from_above = point(0, -1);
    for (kind, expected) in [
        (UnitKind::Infantry, Cover::Heavy),
        (UnitKind::Vehicle, Cover::None),
        (UnitKind::Artillery, Cover::None),
    ] {
        let mut world = world_with_a_wall();
        let id = world.create_unit(point(21, 21), kind, Side::First);
        assert_eq!(
            unit_cover(&world, unit_of(&world, id), from_above),
            expected
        );
        // С другой стороны стенки нет.
        let from_below = unit_cover(&world, unit_of(&world, id), point(0, 1));
        assert_eq!(from_below, Cover::None);
    }
}

#[test]
fn moving_squad_is_not_covered_until_it_stops() {
    let mut world = world_with_a_wall();
    let id = world.create_unit(point(11, 21), UnitKind::Infantry, Side::First);
    world.commands.schedule(
        world.tick,
        Command::MoveTo {
            unit: id,
            target: point(21, 21),
        },
    );
    let mut passed_moving = false;
    for _ in 0..600 {
        world.step();
        let unit = unit_of(&world, id);
        if world.map.cell_at(unit.position) == Some(cell(10, 10)) && !unit.path.is_empty() {
            assert_eq!(unit_cover(&world, unit, point(0, -1)), Cover::None);
            passed_moving = true;
        }
    }
    assert!(passed_moving);
    let unit = unit_of(&world, id);
    assert!(unit.path.is_empty());
    assert_eq!(unit_cover(&world, unit, point(0, -1)), Cover::Heavy);
}

#[test]
fn unit_outside_the_map_is_not_covered() {
    let mut world = world_with_a_wall();
    let id = world.create_unit(point(21, 21), UnitKind::Infantry, Side::First);
    world.units.get_mut(id).expect("юнит есть").position = point(-5, 21);
    let cover = unit_cover(&world, unit_of(&world, id), point(0, -1));
    assert_eq!(cover, Cover::None);
}

#[test]
fn wreck_covers_while_it_lies_there() {
    let mut data = GameData::reference();
    data.wreck_ticks = 10;
    let mut world = World::with_data(1, Map::new(64, 64), data);
    let tank = world.create_unit(point(21, 23), UnitKind::Vehicle, Side::First);
    let squad = world.create_unit(point(21, 21), UnitKind::Infantry, Side::First);
    let from_above = point(0, -1);
    // Живой танк не укрытие.
    let before = unit_cover(&world, unit_of(&world, squad), from_above);
    assert_eq!(before, Cover::None);

    apply_damage(&mut world, tank, u32::MAX);
    world.step();
    assert_eq!(world.wrecks.len(), 1);
    let behind = unit_cover(&world, unit_of(&world, squad), from_above);
    assert_eq!(behind, Cover::Heavy);

    for _ in 0..10 {
        world.step();
    }
    assert!(world.wrecks.is_empty());
    let after = unit_cover(&world, unit_of(&world, squad), from_above);
    assert_eq!(after, Cover::None);
}

// --- Дамп ---

#[test]
fn dump_names_the_covered_sides() {
    let mut world = world_with_a_wall();
    world.map.set_object(cell(20, 20), CellObject::Bushes);
    let at_wall = world.create_unit(point(21, 21), UnitKind::Infantry, Side::First);
    let in_bushes = world.create_unit(point(41, 41), UnitKind::Infantry, Side::First);
    let in_field = world.create_unit(point(61, 61), UnitKind::Infantry, Side::First);
    let dump = |id| unit_dump(&world, unit_of(&world, id));

    let text = dump(at_wall);
    assert!(
        text.contains("\ncover from +x none, -x none, +y heavy, -y none\n"),
        "{text}"
    );
    let text = dump(in_bushes);
    assert!(
        text.contains("\ncover from +x light, -x light, +y light, -y light\n"),
        "{text}"
    );
    assert!(!dump(in_field).contains("cover"));
}
