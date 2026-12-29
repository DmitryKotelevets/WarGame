//! Тесты срока жизни остова: когда он исчезает и что делают юниты, когда
//! клетка снова открылась.
//!
//! Отдельно от `wreck_tests.rs`: там о том, как остов появляется,
//! и файл уже длинный. В обычную сборку модуль не входит.

use crate::command::Command;
use crate::damage::apply_damage;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::map::{CellCoord, Map};
use crate::tick::Tick;
use crate::unit::{Side, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Мир, где остов лежит `wreck_ticks` тиков.
fn world_with(map: Map, wreck_ticks: u32) -> World {
    let mut data = GameData::reference();
    data.wreck_ticks = wreck_ticks;
    World::with_data(0, map, data)
}

/// Машина, которая погибнет в ближайшем шаге.
fn dying_tank(world: &mut World, at: Vec2Fixed) {
    let id = world.create_unit(at, UnitKind::Vehicle, Side::First);
    apply_damage(world, id, u32::MAX);
}

fn step_many(world: &mut World, ticks: u32) {
    for _ in 0..ticks {
        world.step();
    }
}

fn position(world: &World, id: UnitId) -> Vec2Fixed {
    world.units.get(id).expect("жив").position
}

/// Карта 64 на 64 со стеной по x = 32 и проходом в одну клетку y = 32.
/// Середина прохода это точка (65, 65).
fn map_with_a_narrow_pass() -> Map {
    let mut map = Map::new(64, 64);
    for y in 0..64 {
        map.set_passable(CellCoord { x: 32, y }, y == 32);
    }
    map
}

#[test]
fn wreck_lies_exactly_its_time_and_gives_the_cell_back() {
    let clean = Map::new(64, 64);
    let mut world = world_with(Map::new(64, 64), 10);
    dying_tank(&mut world, point(21, 61));
    step_many(&mut world, 10);
    // Шаг гибели и ещё девять: остов на месте.
    assert_eq!(world.wrecks.len(), 1);
    assert_ne!(world.map, clean);
    world.step();
    assert!(world.wrecks.is_empty());
    assert_eq!(world.map, clean);
}

#[test]
fn every_wreck_disappears_at_its_own_time() {
    let mut world = world_with(Map::new(64, 64), 10);
    dying_tank(&mut world, point(21, 61));
    step_many(&mut world, 4);
    dying_tank(&mut world, point(41, 61));
    step_many(&mut world, 6);
    assert_eq!(world.wrecks.len(), 2);
    world.step();
    let second = CellCoord { x: 20, y: 30 };
    assert_eq!(world.wrecks.len(), 1);
    assert_eq!(world.wrecks[0].cell, second);
    assert!(!world.map.is_passable(second));
    step_many(&mut world, 4);
    assert!(world.wrecks.is_empty());
}

#[test]
fn vehicle_dying_as_the_old_wreck_disappears_leaves_a_new_one() {
    let mut world = world_with(Map::new(64, 64), 10);
    dying_tank(&mut world, point(21, 61));
    step_many(&mut world, 10);
    let old = world.wrecks[0];
    dying_tank(&mut world, point(21, 61));
    world.step();
    assert_eq!(world.wrecks.len(), 1);
    assert_eq!(world.wrecks[0].cell, old.cell);
    assert_eq!(world.wrecks[0].disappears_at, Tick::from_raw(20));
    assert!(!world.map.is_passable(old.cell));
}

#[test]
fn closed_pass_opens_again_for_a_new_order() {
    let mut world = world_with(map_with_a_narrow_pass(), 300);
    dying_tank(&mut world, point(65, 65));
    world.step();
    let unit = world.create_unit(point(51, 65), UnitKind::Vehicle, Side::First);
    let target = point(81, 65);
    world.schedule_command(world.tick, Command::MoveTo { unit, target });
    step_many(&mut world, 299);
    assert_eq!(world.wrecks.len(), 1);
    assert!(position(&world, unit).x < Fixed::from_int(64));

    // Брошенный приказ сам не возобновляется.
    step_many(&mut world, 300);
    assert!(world.wrecks.is_empty());
    assert!(position(&world, unit).x < Fixed::from_int(64));
    let state = world.units.get(unit).expect("жив").state;
    assert!(matches!(state, UnitState::Standing { .. }), "{state:?}");

    world.schedule_command(world.tick, Command::MoveTo { unit, target });
    step_many(&mut world, 300);
    assert_eq!(position(&world, unit), target);
}

#[test]
fn new_lifetime_works_only_for_new_wrecks() {
    let mut world = world_with(Map::new(64, 64), 100);
    dying_tank(&mut world, point(21, 61));
    world.step();
    let mut data = GameData::reference();
    data.wreck_ticks = 5;
    world.schedule_command(world.tick, Command::SetGameData(Box::new(data)));
    world.step();
    dying_tank(&mut world, point(41, 61));
    step_many(&mut world, 6);
    // Новый остов уже исчез, старый доживает свой срок.
    assert_eq!(world.wrecks.len(), 1);
    assert_eq!(world.wrecks[0].disappears_at, Tick::from_raw(100));
}

#[test]
fn cell_that_opens_during_a_long_search_breaks_nothing() {
    // Один юнит это личный запрос, четверо это групповой.
    for count in [1, 4] {
        // Карта большая: за один тик поиск её не обойдёт. Цель за длинной
        // стеной, остов лежит у юнитов на дороге.
        let mut map = Map::new(256, 256);
        for y in 10..256 {
            map.set_passable(CellCoord { x: 128, y }, false);
        }
        let mut world = world_with(map, 3);
        dying_tank(&mut world, point(251, 251));
        world.step();
        let mut units = Vec::new();
        for number in 0..count {
            let at = point(101, 301 + number * 3);
            units.push(world.create_unit(at, UnitKind::Vehicle, Side::First));
        }
        let target = point(401, 301);
        let command = if count == 1 {
            Command::MoveTo {
                unit: units[0],
                target,
            }
        } else {
            Command::MoveGroup {
                // Копия: список нужен и команде, и проверке ниже.
                units: units.clone(),
                target,
            }
        };
        world.schedule_command(world.tick, command);
        world.step();
        // Остов исчезает, пока поиск идёт.
        assert!(world.path_queue.active_search_expanded().is_some());
        assert_eq!(world.wrecks.len(), 1);
        step_many(&mut world, 2);
        assert!(world.wrecks.is_empty());
        assert!(world.path_queue.active_search_expanded().is_some());

        step_many(&mut world, 4500);
        for id in &units {
            let distance = (position(&world, *id) - target).length();
            assert!(distance < Fixed::from_int(8), "{count}: {distance:?}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Случайный бой с коротким сроком: остовы появляются и исчезают, пока
    /// юниты едут и ищут пути. Инварианты проверяет каждый `step()`.
    #[test]
    fn map_is_clean_again_after_a_random_battle(
        members in prop::collection::vec(
            (10i32..54, 10i32..54, any::<bool>(), 1u32..=150), 2..20,
        ),
        wreck_ticks in 1u32..60,
    ) {
        let mut hashes = Vec::new();
        for _ in 0..2 {
            let mut world = world_with(Map::new(32, 32), wreck_ticks);
            let mut units = Vec::new();
            for &(x, y, is_second, health) in &members {
                let side = if is_second { Side::Second } else { Side::First };
                let id = world.create_unit(point(x, y), UnitKind::Vehicle, side);
                world.units.get_mut(id).expect("есть").health = health;
                units.push(id);
            }
            let target = point(32, 32);
            world.schedule_command(world.tick, Command::AttackMove { units, target });
            let mut last_death = 0;
            for number in 0..500 {
                let before = world.units.len();
                world.step();
                if world.units.len() < before {
                    last_death = number;
                }
            }
            if 500 - last_death > wreck_ticks {
                prop_assert!(world.wrecks.is_empty());
                prop_assert_eq!(&world.map, &Map::new(32, 32));
            }
            hashes.push(world.hash());
        }
        prop_assert_eq!(hashes[0], hashes[1]);
    }
}
