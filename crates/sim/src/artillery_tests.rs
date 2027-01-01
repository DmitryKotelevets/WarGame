//! Тесты артиллерии: наименьшая дальность и стрельба без башни.
//!
//! Навес сам по себе (полёт, взрыв, разброс) проверяет `lobbed_tests.rs`.
//! Здесь образцовая гаубица: дальность 80, наименьшая 25. Разброс в этих
//! тестах ноль: они о том, кто и когда стреляет, а не куда упадёт снаряд.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::command::Command;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::map::Map;
use crate::modules::Module;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{aimed_damage, choose_target};
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Ровный мир 200 на 200, где гаубица стоит в (20, 60) и смотрит вдоль x.
/// Никто не гибнет.
fn world_with_howitzer() -> (World, UnitId) {
    let mut world = World::with_data(7, Map::new(100, 100), GameData::reference_with_armor());
    if let Some(lob) = &mut world.game_data.weapons[2].lob {
        lob.scatter = Fixed::ZERO;
    }
    disable_chase(&mut world);
    make_tough(&mut world);
    let howitzer = world.create_unit(point(20, 60), UnitKind::Artillery, Side::First);
    (world, howitzer)
}

/// Враг, который стоит где поставлен и не стреляет.
fn enemy(world: &mut World, at: Vec2Fixed) -> UnitId {
    let id = world.create_unit(at, UnitKind::Infantry, Side::Second);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит жив")
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

/// Цели выстрелов юнита `shooter` за `ticks` тиков.
fn shots(world: &mut World, shooter: UnitId, ticks: u32) -> Vec<UnitId> {
    let mut targets = Vec::new();
    for _ in 0..ticks {
        world.step();
        for event in &world.events {
            if let WorldEvent::Shot(shot) = event
                && shot.shooter == shooter
            {
                targets.push(shot.target);
            }
        }
    }
    targets
}

fn choice(world: &World, id: UnitId) -> Option<UnitId> {
    let grid = SpatialGrid::build(&world.map, &world.units);
    choose_target(world, &grid, &aimed_damage(world), unit(world, id))
}

#[test]
fn enemy_closer_than_the_minimum_is_not_a_target() {
    for (x, is_target) in [(44, false), (45, true), (100, true), (101, false)] {
        let (mut world, howitzer) = world_with_howitzer();
        let target = enemy(&mut world, point(x, 60));
        let expected = if is_target { Some(target) } else { None };
        assert_eq!(choice(&world, howitzer), expected, "x = {x}");
        // И выстрела в такого нет.
        assert_eq!(
            !shots(&mut world, howitzer, 60).is_empty(),
            is_target,
            "x = {x}"
        );
    }
}

#[test]
fn far_enemy_is_chosen_over_one_too_close() {
    let (mut world, howitzer) = world_with_howitzer();
    enemy(&mut world, point(30, 60));
    let far = enemy(&mut world, point(90, 60));
    assert_eq!(choice(&world, howitzer), Some(far));
}

#[test]
fn enemy_who_came_inside_between_decisions_is_not_shot() {
    let (mut world, howitzer) = world_with_howitzer();
    let target = enemy(&mut world, point(50, 60));
    assert_eq!(shots(&mut world, howitzer, 30), vec![target]);

    // Ствол заряжен, враг ещё записан целью, но уже рядом. Тик выбран так,
    // чтобы гаубица в нём не думала: её номер 0.
    while world.tick.raw() % 10 != 3 {
        world.step();
    }
    world.units.get_mut(target).expect("жив").position = point(40, 60);
    world.units.get_mut(howitzer).expect("жива").reload_left = 0;
    assert!(matches!(
        unit(&world, howitzer).state,
        UnitState::Attacking { .. }
    ));
    assert_eq!(shots(&mut world, howitzer, 3), vec![]);
}

#[test]
fn pursuit_ignores_the_close_enemy_and_goes_for_the_far_one() {
    let (mut world, howitzer) = world_with_howitzer();
    world.game_data.defensive_chase = Fixed::from_int(10);
    enemy(&mut world, point(30, 70));
    for _ in 0..60 {
        world.step();
    }
    assert_eq!(unit(&world, howitzer).position, point(20, 60));

    // Дальний в 84 м: чуть дальше дальности, но в пределах погони.
    let far = enemy(&mut world, point(104, 60));
    assert!(shots(&mut world, howitzer, 200).contains(&far));
    let moved = (unit(&world, howitzer).position - point(20, 60)).length();
    assert!(moved > Fixed::ONE, "{moved:?}");
}

#[test]
fn attack_move_passes_by_a_close_enemy() {
    let (mut world, howitzer) = world_with_howitzer();
    enemy(&mut world, point(30, 66));
    order(
        &mut world,
        Command::AttackMove {
            units: vec![howitzer],
            target: point(40, 60),
        },
    );
    assert_eq!(shots(&mut world, howitzer, 200), vec![]);
    let left = (unit(&world, howitzer).position - point(40, 60)).length();
    assert!(left < Fixed::ONE, "{left:?}");
}

#[test]
fn ordered_attack_on_a_close_enemy_waits_until_it_leaves() {
    let (mut world, howitzer) = world_with_howitzer();
    let target = enemy(&mut world, point(20, 75));
    order(
        &mut world,
        Command::Attack {
            units: vec![howitzer],
            target,
        },
    );
    assert_eq!(shots(&mut world, howitzer, 100), vec![]);
    // Стоит на месте и смотрит на врага.
    assert_eq!(unit(&world, howitzer).position, point(20, 60));
    let aim = unit(&world, howitzer).aim;
    assert!(aim.y > Fixed::from_ratio(99, 100), "{aim:?}");

    world.units.get_mut(target).expect("жив").position = point(20, 90);
    assert_eq!(shots(&mut world, howitzer, 10), vec![target]);
}

#[test]
fn silent_howitzer_is_not_counted_as_aimed_damage() {
    let (mut world, howitzer) = world_with_howitzer();
    let target = enemy(&mut world, point(30, 60));
    order(
        &mut world,
        Command::Attack {
            units: vec![howitzer],
            target,
        },
    );
    world.step();
    assert_eq!(aimed_damage(&world)[target.index as usize], 0);

    world.units.get_mut(target).expect("жив").position = point(60, 60);
    assert_eq!(aimed_damage(&world)[target.index as usize], 60);
}

#[test]
fn howitzer_fires_only_when_it_stands() {
    let (mut world, howitzer) = world_with_howitzer();
    let target = enemy(&mut world, point(90, 60));
    order(
        &mut world,
        Command::MoveTo {
            unit: howitzer,
            target: point(40, 60),
        },
    );
    world.step();
    while !unit(&world, howitzer).path.is_empty() {
        assert_eq!(shots(&mut world, howitzer, 1), vec![]);
    }
    assert!(shots(&mut world, howitzer, 30).contains(&target));
}

#[test]
fn without_tracks_the_hull_does_not_turn_but_the_gun_works() {
    // Враг сбоку: повернуться к нему нечем.
    let (mut world, howitzer) = world_with_howitzer();
    enemy(&mut world, point(20, 100));
    let modules = &mut world.units.get_mut(howitzer).expect("жива").modules;
    modules.break_module(Module::Tracks, 750);
    assert_eq!(shots(&mut world, howitzer, 100), vec![]);
    assert_eq!(unit(&world, howitzer).heading, point(1, 0));

    // Враг прямо перед стволом.
    let (mut world, howitzer) = world_with_howitzer();
    let target = enemy(&mut world, point(60, 60));
    let modules = &mut world.units.get_mut(howitzer).expect("жива").modules;
    modules.break_module(Module::Tracks, 750);
    assert_eq!(shots(&mut world, howitzer, 30), vec![target]);
}

#[test]
fn dead_howitzer_leaves_a_wreck() {
    let (mut world, howitzer) = world_with_howitzer();
    world.units.get_mut(howitzer).expect("жива").health = 0;
    world.units.mark_for_removal(howitzer);
    world.step();
    assert!(world.units.is_empty());
    assert_eq!(world.wrecks.len(), 1);
}

#[test]
fn hash_depends_on_the_kind() {
    let hash_of = |kind: UnitKind| {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.create_unit(point(5, 5), UnitKind::Vehicle, Side::First);
        // Меняется только вид: здоровье и прочее те же.
        world.units.get_mut(id).expect("создан").kind = kind;
        world.hash()
    };
    assert_ne!(hash_of(UnitKind::Vehicle), hash_of(UnitKind::Artillery));
    assert_ne!(hash_of(UnitKind::Infantry), hash_of(UnitKind::Artillery));
}
