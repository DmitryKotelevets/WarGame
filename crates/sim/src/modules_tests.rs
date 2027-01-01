//! Тесты модулей в целом мире (шаг 8.3.1): что выбивает попадание и чего
//! танк без модуля не может.
//!
//! Параметры с бронёй и модулями (`GameData::reference_with_armor`), ремонт
//! 750 тиков. Модуль почти везде выбивает сам тест: иначе пришлось бы
//! подбирать сид.

use crate::armor::{ArmorSide, Strike};
use crate::command::Command;
use crate::damage::apply_hits;
use crate::event::{Hit, WorldEvent};
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::invariants::check_invariants;
use crate::map::Map;
use crate::modules::{Module, Modules};
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{aimed_damage, choose_target};
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

const REPAIR: u32 = 750;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

fn unit_mut(world: &mut World, id: UnitId) -> &mut Unit {
    world.units.get_mut(id).expect("юнит никто не удалял")
}

fn steps(world: &mut World, count: u32) {
    for _ in 0..count {
        world.step();
    }
}

/// Мир с одним своим танком в `at`, курс на восток.
fn world_with_tank(at: Vec2Fixed) -> (World, UnitId) {
    let data = GameData::reference_with_armor();
    let mut world = World::with_data(1, Map::new(64, 64), data);
    let tank = world.create_unit(at, UnitKind::Vehicle, Side::First);
    (world, tank)
}

/// Враг, который сам ничего не делает.
fn quiet_enemy(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    let id = world.create_unit(at, kind, Side::Second);
    unit_mut(world, id).stance = Stance::HoldFire;
    id
}

fn break_module(world: &mut World, id: UnitId, module: Module) {
    unit_mut(world, id).modules.break_module(module, REPAIR);
}

fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
    world.schedule_command(world.tick, Command::MoveTo { unit, target });
}

fn order_attack(world: &mut World, unit: UnitId, target: UnitId) {
    let units = vec![unit];
    world.schedule_command(world.tick, Command::Attack { units, target });
}

/// Сколько выстрелов сделал `shooter` за `count` тиков.
fn shots_in(world: &mut World, shooter: UnitId, count: u32) -> u32 {
    let mut shots = 0;
    for _ in 0..count {
        world.step();
        for event in &world.events {
            if let WorldEvent::Shot(shot) = event
                && shot.shooter == shooter
            {
                shots += 1;
            }
        }
    }
    shots
}

fn hit(target: UnitId, side: ArmorSide, is_pierced: bool, damage: u32) -> Hit {
    Hit {
        shooter: target,
        target,
        position: Vec2Fixed::ZERO,
        flight: None,
        strike: Strike {
            side,
            is_pierced,
            damage,
        },
    }
}

#[test]
fn piercing_hits_break_modules_of_their_side_and_report_them() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    make_tough(&mut world);
    for (side, allowed) in [
        (ArmorSide::Front, [Module::Gun, Module::Tracks]),
        (ArmorSide::Side, [Module::Tracks, Module::Gun]),
        (ArmorSide::Rear, [Module::Engine, Module::Tracks]),
    ] {
        let mut counts = [0, 0];
        for _ in 0..600 {
            unit_mut(&mut world, tank).modules = Modules::INTACT;
            world.events.clear();
            let hit = hit(tank, side, true, 1);
            apply_hits(&mut world, &[hit]);

            assert_eq!(world.events[0], WorldEvent::Hit(hit));
            let broken = unit(&world, tank).modules.broken();
            match world.events.get(1) {
                None => assert!(broken.is_empty()),
                Some(WorldEvent::ModuleBroken(event)) => {
                    assert_eq!(event.unit, tank);
                    assert_eq!(broken, vec![(event.module, REPAIR)]);
                    let number = allowed.iter().position(|module| *module == event.module);
                    counts[number.expect("модуль этой стороны")] += 1;
                }
                Some(other) => panic!("лишнее событие {other:?}"),
            }
        }
        // Ждём около 200 и 100 из 600.
        assert!((150..250).contains(&counts[0]), "{side:?}: {counts:?}");
        assert!((60..140).contains(&counts[1]), "{side:?}: {counts:?}");
    }
}

#[test]
fn blocked_and_deadly_hits_and_infantry_leave_modules_and_the_rng_alone() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    let infantry = world.create_unit(point(70, 60), UnitKind::Infantry, Side::First);
    let before = world.rng.state();
    for _ in 0..30 {
        apply_hits(&mut world, &[hit(tank, ArmorSide::Side, false, 1)]);
        apply_hits(&mut world, &[hit(infantry, ArmorSide::Side, true, 1)]);
    }
    // Последнее попадание убивает.
    apply_hits(&mut world, &[hit(tank, ArmorSide::Side, true, 1000)]);
    assert_eq!(world.rng.state(), before);
    assert_eq!(unit(&world, tank).modules, Modules::INTACT);
    assert_eq!(unit(&world, infantry).modules, Modules::INTACT);
}

#[test]
fn tank_without_tracks_stays_and_then_finishes_its_order() {
    let (mut world, tank) = world_with_tank(point(60, 40));
    break_module(&mut world, tank, Module::Tracks);
    let heading = unit(&world, tank).heading;
    order_move(&mut world, tank, point(60, 60));
    steps(&mut world, REPAIR - 1);
    assert_eq!(unit(&world, tank).position, point(60, 40));
    assert_eq!(unit(&world, tank).heading, heading);
    assert_eq!(unit(&world, tank).speed, Fixed::ZERO);
    steps(&mut world, 200);
    assert_eq!(unit(&world, tank).position, point(60, 60));
}

#[test]
fn tank_without_tracks_still_aims_and_fires() {
    let (mut world, tank) = world_with_tank(point(60, 40));
    let enemy = quiet_enemy(&mut world, point(60, 70), UnitKind::Vehicle);
    make_tough(&mut world);
    break_module(&mut world, tank, Module::Tracks);
    let heading = unit(&world, tank).heading;
    order_attack(&mut world, tank, enemy);
    assert!(shots_in(&mut world, tank, 300) >= 2);
    assert_eq!(unit(&world, tank).heading, heading);
}

#[test]
fn tank_without_tracks_keeps_its_order_next_to_an_enemy() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    quiet_enemy(&mut world, point(64, 60), UnitKind::Vehicle);
    make_tough(&mut world);
    break_module(&mut world, tank, Module::Tracks);
    order_move(&mut world, tank, point(60, 90));
    // Вдвое дольше терпения из `blocked_stop.rs`.
    steps(&mut world, 200);
    assert_eq!(unit(&world, tank).state, UnitState::Moving);
    assert_eq!(unit(&world, tank).destination(), Some(point(60, 90)));
}

#[test]
fn friends_drive_around_a_tank_without_tracks() {
    // Оба едут на восток. Целого попутного задний не объезжал бы, а толкал.
    let (mut world, broken) = world_with_tank(point(40, 60));
    let follower = world.create_unit(point(25, 60), UnitKind::Vehicle, Side::First);
    break_module(&mut world, broken, Module::Tracks);
    order_move(&mut world, broken, point(100, 60));
    order_move(&mut world, follower, point(70, 60));
    steps(&mut world, 300);
    assert_eq!(unit(&world, follower).position, point(70, 60));
    let shift = (unit(&world, broken).position - point(40, 60)).length();
    assert!(shift < Fixed::ONE, "сдвинут на {shift:?}");
}

#[test]
fn enemy_does_not_push_a_tank_without_tracks() {
    let (mut world, tank) = world_with_tank(point(40, 60));
    unit_mut(&mut world, tank).stance = Stance::HoldFire;
    break_module(&mut world, tank, Module::Tracks);
    order_move(&mut world, tank, point(100, 60));
    let mut enemies = Vec::new();
    for y in [58, 60, 62] {
        enemies.push(quiet_enemy(&mut world, point(50, y), UnitKind::Vehicle));
    }
    for (enemy, y) in enemies.into_iter().zip([58, 60, 62]) {
        order_move(&mut world, enemy, point(20, y));
    }
    steps(&mut world, 200);
    assert_eq!(unit(&world, tank).position, point(40, 60));
}

/// Пара одной группы, которой выгодно поменяться: ближний едет дальше.
/// Возвращает, куда едет первый после одного тика.
fn destination_after_a_meeting(tracks: u32) -> Option<Vec2Fixed> {
    let (mut world, first) = world_with_tank(point(38, 60));
    let second = world.create_unit(point(40, 60), UnitKind::Vehicle, Side::First);
    for (id, target) in [(first, point(60, 60)), (second, point(50, 60))] {
        let unit = unit_mut(&mut world, id);
        unit.drive_along(vec![target]);
        unit.group_order = Some(1);
    }
    unit_mut(&mut world, first).modules.tracks = tracks;
    world.step();
    unit(&world, first).destination()
}

#[test]
fn tank_without_tracks_does_not_swap_places() {
    assert_eq!(destination_after_a_meeting(0), Some(point(50, 60)));
    assert_eq!(destination_after_a_meeting(REPAIR), Some(point(60, 60)));
}

#[test]
fn tank_without_tracks_or_gun_does_not_chase() {
    for (broken, drives) in [
        (None, true),
        (Some(Module::Engine), true),
        (Some(Module::Tracks), false),
        (Some(Module::Gun), false),
    ] {
        let (mut world, tank) = world_with_tank(point(40, 60));
        quiet_enemy(&mut world, point(85, 60), UnitKind::Infantry);
        if let Some(module) = broken {
            break_module(&mut world, tank, module);
        }
        steps(&mut world, 30);
        let has_moved = unit(&world, tank).position != point(40, 60);
        assert_eq!(has_moved, drives, "{broken:?}");
        assert_eq!(unit(&world, tank).path.is_empty(), !drives, "{broken:?}");
    }
}

#[test]
fn tank_without_an_engine_drives_three_times_slower() {
    let (mut world, tank) = world_with_tank(point(10, 60));
    let full = world.game_data.vehicle.max_speed;
    order_move(&mut world, tank, point(120, 60));
    steps(&mut world, 60);
    assert_eq!(unit(&world, tank).speed, full);
    unit_mut(&mut world, tank).modules.engine = 100;
    for _ in 0..99 {
        world.step();
        assert_eq!(unit(&world, tank).speed, full / Fixed::from_int(3));
    }
    steps(&mut world, 60);
    assert_eq!(unit(&world, tank).speed, full);
}

#[test]
fn tank_without_a_gun_aims_but_fires_only_after_the_repair() {
    let (mut world, tank) = world_with_tank(point(60, 40));
    let enemy = quiet_enemy(&mut world, point(60, 70), UnitKind::Vehicle);
    disable_chase(&mut world);
    make_tough(&mut world);
    break_module(&mut world, tank, Module::Gun);
    order_attack(&mut world, tank, enemy);
    assert_eq!(shots_in(&mut world, tank, REPAIR - 1), 0);
    // Башня всё это время смотрит на врага.
    assert!(unit(&world, tank).aim.y > Fixed::from_ratio(99, 100));
    assert_eq!(shots_in(&mut world, tank, 1), 1);
}

#[test]
fn tank_without_a_gun_stops_before_the_enemy_when_attack_moving() {
    let (mut world, tank) = world_with_tank(point(20, 60));
    quiet_enemy(&mut world, point(80, 60), UnitKind::Vehicle);
    make_tough(&mut world);
    break_module(&mut world, tank, Module::Gun);
    let command = Command::AttackMove {
        units: vec![tank],
        target: point(110, 60),
    };
    world.schedule_command(world.tick, command);
    steps(&mut world, 400);
    assert!(unit(&world, tank).position.x < Fixed::from_int(50));
}

#[test]
fn broken_gun_does_not_count_as_finishing_the_enemy_off() {
    let (mut world, tank) = world_with_tank(point(60, 40));
    let enemy = quiet_enemy(&mut world, point(60, 70), UnitKind::Infantry);
    unit_mut(&mut world, tank).state = UnitState::Attacking {
        target: enemy,
        reason: AttackReason::Ordered,
    };
    let slot = enemy.index as usize;
    assert_eq!(aimed_damage(&world)[slot], 60);
    break_module(&mut world, tank, Module::Gun);
    let aimed = aimed_damage(&world);
    assert_eq!(aimed[slot], 0);
    // Прежнюю цель танк при этом выбирает снова.
    let grid = SpatialGrid::build(&world.map, &world.units);
    let choice = choose_target(&world, &grid, &aimed, unit(&world, tank));
    assert_eq!(choice, Some(enemy));
}

#[test]
fn every_module_is_repaired_on_its_own() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    let modules = |world: &World| unit(world, tank).modules;
    break_module(&mut world, tank, Module::Gun);
    steps(&mut world, 100);
    break_module(&mut world, tank, Module::Engine);
    steps(&mut world, REPAIR - 101);
    assert_eq!(modules(&world).gun, 1);
    world.step();
    assert_eq!((modules(&world).gun, modules(&world).engine), (0, 100));
    // Ещё одно попадание в двигатель: ремонт с начала.
    break_module(&mut world, tank, Module::Engine);
    steps(&mut world, REPAIR - 1);
    assert_eq!(modules(&world).engine, 1);
    world.step();
    assert_eq!(modules(&world), Modules::INTACT);
}

#[test]
fn hash_depends_on_every_module() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    let mut hashes = vec![world.hash()];
    for module in [Module::Tracks, Module::Engine, Module::Gun] {
        unit_mut(&mut world, tank).modules = Modules::INTACT;
        break_module(&mut world, tank, module);
        hashes.push(world.hash());
    }
    for first in 0..hashes.len() {
        for second in (first + 1)..hashes.len() {
            assert_ne!(hashes[first], hashes[second], "{first} и {second}");
        }
    }
}

#[test]
fn new_parameters_shorten_the_repair() {
    for (new_repair, expected) in [(Some(50), 49), (None, 0)] {
        let (mut world, tank) = world_with_tank(point(60, 60));
        break_module(&mut world, tank, Module::Tracks);
        let mut data = GameData::reference_with_armor();
        data.vehicle.module_repair_ticks = new_repair;
        world.schedule_command(world.tick, Command::SetGameData(Box::new(data)));
        world.step();
        // Команда укоротила срок, и один тик ремонта уже прошёл.
        assert_eq!(unit(&world, tank).modules.tracks, expected);
    }
}

#[test]
#[should_panic(expected = "invariant violated: module repair is out of range")]
fn repair_longer_than_the_full_one_fails_the_check() {
    let (mut world, tank) = world_with_tank(point(60, 60));
    unit_mut(&mut world, tank).modules.gun = REPAIR + 1;
    check_invariants(&world);
}
