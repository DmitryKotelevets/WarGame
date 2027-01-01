//! Тесты боя целиком: урон, винтовка, случайность и события.
//!
//! Они вынесены в отдельный файл, потому что проверяют работу сразу
//! трёх модулей (`firing.rs`, `shell.rs`, `damage.rs`) через `step()`.
//! В обычную сборку модуль не входит.

use crate::armor::{ArmorSide, Strike};
use crate::event::{Hit, Shot, WorldEvent};
use crate::firing::fire_weapons;
use crate::fixed::Fixed;
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{AttackReason, Side, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn flat_world(seed: u64) -> World {
    World::new(seed, Map::new(64, 64))
}

fn health(world: &World, id: UnitId) -> u32 {
    world.units.get(id).expect("юнит есть").health
}

fn order_attack(world: &mut World, shooter: UnitId, target: UnitId) {
    world.units.get_mut(shooter).expect("юнит есть").state = UnitState::Attacking {
        target,
        reason: AttackReason::Ordered,
    };
}

/// Стрелок в (20, 60) атакует машину в `target`. Она смотрит от стрелка
/// и, пока не развернётся, в ответ не стреляет.
fn duel(seed: u64, kind: UnitKind, target: Vec2Fixed) -> (World, UnitId, UnitId) {
    let mut world = flat_world(seed);
    let shooter = world.create_unit(point(20, 60), kind, Side::First);
    let target = world.create_unit(target, UnitKind::Vehicle, Side::Second);
    order_attack(&mut world, shooter, target);
    (world, shooter, target)
}

/// Попадания последнего тика.
fn hits(world: &World) -> Vec<Hit> {
    let mut hits = Vec::new();
    for event in &world.events {
        match event {
            WorldEvent::Hit(hit) => hits.push(*hit),
            WorldEvent::Shot(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_)
            | WorldEvent::Died(_) => {}
        }
    }
    hits
}

/// Выстрелы без остальных систем тика.
fn fire(world: &mut World) {
    let grid = SpatialGrid::build(&world.map, &world.units);
    fire_weapons(world, &grid);
}

/// Выстрелы последнего тика.
fn shots(world: &World) -> Vec<Shot> {
    let mut shots = Vec::new();
    for event in &world.events {
        match event {
            WorldEvent::Shot(shot) => shots.push(*shot),
            WorldEvent::Hit(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_)
            | WorldEvent::Died(_) => {}
        }
    }
    shots
}

/// Сколько из `count` выстрелов винтовки попали в цель на расстоянии
/// `distance`. Между выстрелами оружие заряжается вручную.
fn rifle_hits(distance: i32, count: u32) -> u32 {
    let (mut world, shooter, _) = duel(7, UnitKind::Infantry, point(20 + distance, 60));
    let mut hit_count = 0;
    for _ in 0..count {
        world.units.get_mut(shooter).expect("есть").reload_left = 0;
        world.events.clear();
        fire(&mut world);
        assert_eq!(shots(&world).len(), 1);
        hit_count += u32::try_from(hits(&world).len()).expect("не больше одного");
    }
    hit_count
}

#[test]
fn shell_takes_health_from_whom_it_hits_not_from_the_target() {
    let (mut world, shooter, target) = duel(0, UnitKind::Vehicle, point(50, 60));
    let in_the_way = world.create_unit(point(35, 60), UnitKind::Infantry, Side::Second);
    world.units.get_mut(in_the_way).expect("есть").health = 40;
    world.game_data.weapons[1].damage = 15;
    fire(&mut world);
    world.units.get_mut(shooter).expect("есть").stand_here();

    // Правка файла в полёте на летящий снаряд не действует.
    world.game_data.weapons[1].damage = 1;
    let mut seen = Vec::new();
    while !world.shells.is_empty() {
        world.events.clear();
        let grid = crate::spatial_grid::SpatialGrid::build(&world.map, &world.units);
        crate::shell::move_shells(&mut world, &grid);
        seen.extend(hits(&world));
    }

    assert_eq!(health(&world, in_the_way), 25);
    assert_eq!(health(&world, target), 300);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].shooter, shooter);
    assert_eq!(seen[0].target, in_the_way);
    assert_eq!(seen[0].strike.damage, 15);
    // Точка касания: ближний край круга, а не его центр.
    let radius = world.units.get(in_the_way).expect("есть").radius;
    let expected = point(35, 60) - Vec2Fixed::new(radius, Fixed::ZERO);
    assert!((seen[0].position - expected).length() < Fixed::from_ratio(1, 100));
}

#[test]
fn rifle_always_hits_point_blank_and_half_the_time_at_the_edge() {
    assert_eq!(rifle_hits(0, 1000), 1000);
    let at_the_edge = rifle_hits(30, 1000);
    assert!((450..=550).contains(&at_the_edge), "{at_the_edge}");
    let half_way = rifle_hits(15, 1000);
    assert!((700..=800).contains(&half_way), "{half_way}");
}

#[test]
fn rifle_takes_health_only_from_its_target() {
    let (mut world, shooter, target) = duel(0, UnitKind::Infantry, point(20, 60));
    let bystander = world.create_unit(point(21, 60), UnitKind::Infantry, Side::Second);
    fire(&mut world);
    assert_eq!(health(&world, target), 295);
    assert_eq!(health(&world, bystander), 40);
    let expected = Hit {
        shooter,
        target,
        position: point(20, 60),
        flight: Some(point(1, 0)),
        // Стрелок в той же точке и смотрит туда же: попал сзади.
        strike: Strike {
            side: ArmorSide::Rear,
            is_pierced: true,
            damage: 5,
        },
    };
    assert_eq!(hits(&world), vec![expected]);
}

#[test]
fn only_a_rifle_shot_takes_a_random_number() {
    for (kind, reload_left, numbers) in [
        (UnitKind::Infantry, 0, 1),
        (UnitKind::Infantry, 5, 0),
        (UnitKind::Vehicle, 0, 0),
    ] {
        let (mut world, shooter, _) = duel(3, kind, point(40, 60));
        world.units.get_mut(shooter).expect("есть").reload_left = reload_left;
        let mut expected = world.rng;
        for _ in 0..numbers {
            expected.next_u64();
        }
        fire(&mut world);
        assert_eq!(world.rng, expected, "{kind:?}, перезарядка {reload_left}");
    }
}

/// Две шеренги по пять пехотинцев на краю дальности винтовки.
fn fight(seed: u64) -> World {
    let mut world = flat_world(seed);
    for number in 0..5 {
        world.create_unit(point(20, 40 + 4 * number), UnitKind::Infantry, Side::First);
        world.create_unit(point(48, 40 + 4 * number), UnitKind::Infantry, Side::Second);
    }
    for _ in 0..150 {
        world.step();
    }
    world
}

#[test]
fn one_seed_gives_one_fight_and_another_seed_another() {
    let healths = |world: &World| -> Vec<u32> { world.units.iter().map(|u| u.health).collect() };
    let first = fight(1);
    assert_eq!(first.hash(), fight(1).hash());
    assert!(healths(&first).iter().any(|health| *health < 40));
    assert_ne!(healths(&first), healths(&fight(2)));
}

#[test]
fn two_shooting_each_other_in_one_tick_both_die() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = flat_world(0);
        // Вплотную: винтовка не промахивается, снаряд попадает в том же тике.
        let first = world.create_unit(point(20, 60), kind, Side::First);
        let second = world.create_unit(point(20, 60), kind, Side::Second);
        order_attack(&mut world, first, second);
        order_attack(&mut world, second, first);
        for id in [first, second] {
            world.units.get_mut(id).expect("есть").health = 2;
        }
        world.step();
        assert_eq!(hits(&world).len(), 2, "{kind:?}");
        assert!(world.units.is_empty(), "{kind:?}");
    }
}

#[test]
fn events_are_of_the_last_tick_only() {
    let (mut world, shooter, target) = duel(0, UnitKind::Vehicle, point(50, 60));
    world.step();
    let expected = Shot {
        shooter,
        shooter_kind: UnitKind::Vehicle,
        target,
        from: point(20, 60),
        to: point(50, 60),
    };
    // Цель смотрит от стрелка и в этом тике не отвечает.
    assert_eq!(world.events, vec![WorldEvent::Shot(expected)]);
    world.step();
    assert!(world.events.is_empty());
}

#[test]
fn rifle_miss_is_a_shot_without_a_hit() {
    let (mut world, shooter, target) = duel(0, UnitKind::Infantry, point(50, 60));
    let mut misses = 0;
    for _ in 0..50 {
        world.units.get_mut(shooter).expect("есть").reload_left = 0;
        world.events.clear();
        let health_before = health(&world, target);
        fire(&mut world);
        assert_eq!(shots(&world).len(), 1);
        if hits(&world).is_empty() {
            misses += 1;
            assert_eq!(health(&world, target), health_before);
        }
    }
    assert!(misses > 0);
}

#[test]
fn events_do_not_change_the_hash() {
    let (mut world, shooter, target) = duel(0, UnitKind::Vehicle, point(50, 60));
    let before = world.hash();
    world.events.push(WorldEvent::Shot(Shot {
        shooter,
        shooter_kind: UnitKind::Vehicle,
        target,
        from: point(1, 1),
        to: point(2, 2),
    }));
    assert_eq!(world.hash(), before);
}

#[test]
fn shell_of_a_vanished_shooter_still_reports_a_hit() {
    let (mut world, shooter, target) = duel(0, UnitKind::Vehicle, point(50, 60));
    world.step();
    assert_eq!(world.shells.len(), 1);
    world.units.mark_for_removal(shooter);
    let mut seen = Vec::new();
    while !world.shells.is_empty() {
        world.step();
        seen.extend(hits(&world));
    }
    assert!(world.units.get(shooter).is_none());
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].shooter, seen[0].target), (shooter, target));
    assert_eq!(health(&world, target), 240);
}
