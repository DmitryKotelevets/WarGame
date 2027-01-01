//! Тесты низкой стенки и кустов: карта, хеш, файл, линия огня, снаряд, ход.
//!
//! Отдельный файл, потому что правило одно, а модулей много: стенка закрывает
//! дорогу, но не огонь, кусты не закрывают ничего.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::command::Command;
use crate::damage::apply_damage;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::hash::StateHasher;
use crate::line_of_fire::is_line_of_fire_clear;
use crate::map::{CellCoord, CellObject, Map};
use crate::map_picture::map_picture;
use crate::map_text::parse_map;
use crate::shell::Shell;
use crate::stance::Stance;
use crate::straight_way::is_straight_way_clear;
use crate::test_maps::{disable_chase, make_tough, map_from};
use crate::unit::{Side, UNIT_RADIUS, UnitId, UnitKind};
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;
use crate::wall_push::push_out_of_walls;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn cell(x: u32, y: u32) -> CellCoord {
    CellCoord { x, y }
}

// --- Карта и хеш ---

#[test]
fn objects_decide_who_passes_and_what_stops_fire() {
    // Слева направо: земля, стена, стенка, кусты.
    let map = map_from(&[".#=*"]);
    let mut answers = Vec::new();
    for x in 0..4 {
        let place = cell(x, 0);
        answers.push((
            map.object(place),
            map.is_passable(place),
            map.is_open_to_fire(place),
        ));
    }
    assert_eq!(
        answers,
        vec![
            (CellObject::None, true, true),
            (CellObject::None, false, false),
            (CellObject::LowWall, false, true),
            (CellObject::Bushes, true, true),
        ]
    );
    map.check_invariants();
}

#[test]
fn object_can_be_replaced_and_removed() {
    let mut map = Map::new(2, 1);
    map.set_object(cell(1, 0), CellObject::LowWall);
    map.set_object(cell(1, 0), CellObject::Bushes);
    assert!(map.is_passable(cell(1, 0)));
    map.set_object(cell(1, 0), CellObject::LowWall);
    map.set_object(cell(1, 0), CellObject::None);
    assert_eq!(map, Map::new(2, 1));
}

#[test]
#[should_panic(expected = "invariant violated: passable low wall")]
fn passable_low_wall_is_caught() {
    let mut map = Map::new(2, 1);
    map.set_object(cell(1, 0), CellObject::LowWall);
    map.set_passable(cell(1, 0), true);
    map.check_invariants();
}

fn hash_of(map: &Map) -> u64 {
    let mut hasher = StateHasher::new();
    map.hash_into(&mut hasher);
    hasher.finish().raw()
}

#[test]
fn every_kind_of_cell_has_its_own_hash() {
    let mut bushes_under_a_wreck = map_from(&["*"]);
    bushes_under_a_wreck.set_passable(cell(0, 0), false);
    let maps = [
        map_from(&["."]),
        map_from(&["#"]),
        map_from(&["="]),
        map_from(&["*"]),
        bushes_under_a_wreck,
    ];
    for first in 0..maps.len() {
        for second in first + 1..maps.len() {
            assert_ne!(
                hash_of(&maps[first]),
                hash_of(&maps[second]),
                "{first} и {second}"
            );
        }
    }
}

// --- Остов в кустах ---

#[test]
fn wreck_closes_the_bushes_for_a_while_and_they_stay_bushes() {
    let mut map = Map::new(64, 64);
    map.set_object(cell(10, 30), CellObject::Bushes);
    let clean = map.clone();
    let mut data = GameData::reference();
    data.wreck_ticks = 10;
    let mut world = World::with_data(0, map, data);
    let tank = world.create_unit(point(21, 61), UnitKind::Vehicle, Side::First);
    apply_damage(&mut world, tank, u32::MAX);
    world.step();
    assert!(!world.map.is_passable(cell(10, 30)));
    assert!(!world.map.is_open_to_fire(cell(10, 30)));
    // На рисунке карты остов закрывает собой кусты.
    assert!(map_picture(&world.map, &world.units, &world.wrecks).contains('x'));
    for _ in 0..10 {
        world.step();
    }
    assert!(world.wrecks.is_empty());
    assert_eq!(world.map, clean);
}

// --- Файл и рисунок ---

#[test]
fn picture_of_a_map_with_objects_can_be_parsed_back() {
    let cells = "..=*\n#=.*\n";
    let map = parse_map(&format!("size 4 2\ncells\n{cells}")).expect("карта правильная");
    assert_eq!(map_picture(&map, &UnitStore::new(), &[]), cells);
    // Верхняя строка файла это дальний ряд.
    assert_eq!(map.object(cell(2, 1)), CellObject::LowWall);
    assert_eq!(map.object(cell(3, 0)), CellObject::Bushes);
}

// --- Линия огня ---

#[test]
fn line_goes_over_the_low_wall_but_the_way_does_not() {
    let map = map_from(&["..=..", "....."]);
    let (from, to) = (point(1, 3), point(9, 3));
    assert!(is_line_of_fire_clear(&map, from, to));
    assert!(!is_straight_way_clear(&map, from, to));
}

#[test]
fn corner_of_a_low_wall_does_not_close_the_line() {
    // Линия из (1, 1) в (3, 3) идёт ровно через общий угол четырёх клеток.
    for (rows, is_clear) in [
        (["=.", ".="], true),
        (["=.", ".#"], false),
        (["#.", ".="], false),
    ] {
        let map = map_from(&rows);
        let answer = is_line_of_fire_clear(&map, point(1, 1), point(3, 3));
        assert_eq!(answer, is_clear, "{rows:?}");
    }
}

#[test]
fn high_wall_behind_the_low_one_closes_the_line() {
    let map = map_from(&["..=#.."]);
    assert!(!is_line_of_fire_clear(&map, point(1, 1), point(11, 1)));
}

/// Карта 12 на 12 по списку чисел от 0 до 9: 0 стена, 1 и 2 стенка,
/// 3 и 4 кусты, остальное земля.
fn map_with_objects(numbers: &[u8]) -> Map {
    let mut map = Map::new(12, 12);
    for (index, number) in numbers.iter().enumerate() {
        let place = cell(index as u32 % 12, index as u32 / 12);
        match number {
            0 => map.set_passable(place, false),
            1 | 2 => map.set_object(place, CellObject::LowWall),
            3 | 4 => map.set_object(place, CellObject::Bushes),
            _ => {}
        }
    }
    map
}

proptest! {
    /// Кого вижу я, тот видит меня. Стенки и кусты для линии всё равно что
    /// голая земля.
    #[test]
    fn line_is_the_same_both_ways_and_ignores_objects(
        numbers in prop::collection::vec(0u8..10, 144),
        from_x in 0i32..96, from_y in 0i32..96,
        to_x in 0i32..96, to_y in 0i32..96,
    ) {
        let quarters = |x, y| Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4));
        let (from, to) = (quarters(from_x, from_y), quarters(to_x, to_y));
        let map = map_with_objects(&numbers);
        let mut bare = map.clone();
        for y in 0..12 {
            for x in 0..12 {
                if map.object(cell(x, y)) != CellObject::None {
                    bare.set_object(cell(x, y), CellObject::None);
                }
            }
        }
        let there = is_line_of_fire_clear(&map, from, to);
        prop_assert_eq!(there, is_line_of_fire_clear(&map, to, from));
        prop_assert_eq!(there, is_line_of_fire_clear(&bare, from, to));
    }
}

// --- Снаряд и выстрел ---

/// Мир 128 на 128, где на x от 40 до 42 и y от 50 до 70 стоит стенка.
fn world_with_a_low_wall() -> World {
    let mut map = Map::new(64, 64);
    for y in 25..35 {
        map.set_object(cell(20, y), CellObject::LowWall);
    }
    let mut world = World::with_data(7, map, GameData::reference_with_armor());
    disable_chase(&mut world);
    make_tough(&mut world);
    world
}

/// Снаряд первой стороны в точке (30, 60), летит вдоль x.
fn shell_along_x(metres_per_tick: i32) -> Shell {
    Shell {
        position: point(30, 60),
        step: point(metres_per_tick, 0),
        side: Side::First,
        ticks_left: 30,
        damage: 60,
        penetration: 100,
        shooter: UnitId {
            index: 99,
            generation: 0,
        },
        lob: None,
    }
}

/// Кого ранили все летящие снаряды до конца своего полёта.
fn hurt_by_shells(world: &mut World) -> Vec<UnitId> {
    let mut hurt = Vec::new();
    while !world.shells.is_empty() {
        world.step();
        for event in &world.events {
            if let WorldEvent::Hit(hit) = event {
                hurt.push(hit.target);
            }
        }
    }
    hurt
}

/// Кого ранил снаряд, летящий от (30, 60) вдоль x.
fn hurt_by_a_shell(world: &mut World, metres_per_tick: i32) -> Vec<UnitId> {
    world.shells.push(shell_along_x(metres_per_tick));
    hurt_by_shells(world)
}

fn quiet_enemy(world: &mut World, x: i32, y: i32) -> UnitId {
    let id = world.create_unit(point(x, y), UnitKind::Infantry, Side::Second);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

#[test]
fn shell_flies_over_the_low_wall_at_any_speed() {
    // 43 это враг, прижатый к стенке вплотную, 48 стоит поодаль.
    for enemy_x in [43, 48] {
        for speed in [1, 2, 3, 4, 9] {
            let mut world = world_with_a_low_wall();
            let enemy = quiet_enemy(&mut world, enemy_x, 60);
            let hurt = hurt_by_a_shell(&mut world, speed);
            assert_eq!(hurt, vec![enemy], "x {enemy_x}, скорость {speed}");
        }
    }
}

#[test]
fn shell_hits_an_enemy_it_touches_exactly_at_the_edge_of_the_low_wall() {
    // Край стенки x = 40 принадлежит самой стенке, и снаряд, летящий
    // справа налево, касается врага в (39, 60) ровно на нём.
    for speed in [1, 4, 9] {
        let mut world = world_with_a_low_wall();
        let enemy = quiet_enemy(&mut world, 39, 60);
        world.shells.push(Shell {
            position: point(52, 60),
            ..shell_along_x(-speed)
        });
        assert_eq!(hurt_by_shells(&mut world), vec![enemy], "{speed}");
    }
}

#[test]
fn shell_still_dies_in_a_high_wall_behind_the_low_one() {
    for speed in [1, 4, 9] {
        let mut world = world_with_a_low_wall();
        for y in 25..35 {
            world.map.set_passable(cell(22, y), false);
        }
        quiet_enemy(&mut world, 48, 60);
        assert_eq!(hurt_by_a_shell(&mut world, speed), vec![], "{speed}");
    }
}

#[test]
fn rifle_and_gun_choose_and_hit_the_enemy_behind_the_low_wall() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = world_with_a_low_wall();
        let shooter = world.create_unit(point(35, 60), kind, Side::First);
        let enemy = quiet_enemy(&mut world, 43, 60);
        let mut hits = 0;
        for _ in 0..300 {
            world.step();
            for event in &world.events {
                if let WorldEvent::Hit(hit) = event {
                    assert_eq!((hit.shooter, hit.target), (shooter, enemy));
                    hits += 1;
                }
            }
        }
        assert!(hits > 0, "{kind:?}");
    }
}

// --- Движение ---

#[test]
fn unit_goes_through_the_bushes_and_around_the_low_wall() {
    for (object, goes_straight) in [(CellObject::Bushes, true), (CellObject::LowWall, false)] {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut map = Map::new(64, 64);
            for y in 25..35 {
                map.set_object(cell(20, y), object);
            }
            let mut world = World::new(0, map);
            let unit = world.create_unit(point(31, 61), kind, Side::First);
            let target = point(51, 61);
            world.schedule_command(world.tick, Command::MoveTo { unit, target });
            let mut was_inside = false;
            for _ in 0..600 {
                world.step();
                let position = world.units.get(unit).expect("жив").position;
                let place = world.map.cell_at(position).expect("на карте");
                was_inside = was_inside || world.map.object(place) == object;
                // Корпус пехоты в стенку не заходит (у машины он может зайти
                // на повороте, и она выталкивается, см. `movement.rs`).
                if kind == UnitKind::Infantry {
                    let pushed = push_out_of_walls(&world.map, position, UNIT_RADIUS);
                    let overlap = (pushed - position).length();
                    assert!(
                        overlap < Fixed::from_ratio(1, 10),
                        "{object:?}: {overlap:?}"
                    );
                }
            }
            let position = world.units.get(unit).expect("жив").position;
            assert_eq!(position, target, "{object:?}, {kind:?}");
            assert_eq!(was_inside, goes_straight, "{object:?}, {kind:?}");
        }
    }
}
