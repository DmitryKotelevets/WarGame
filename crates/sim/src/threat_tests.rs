//! Тесты разворота лбом к угрозе в целом мире (шаг 8.4).
//!
//! Мир берёт параметры с бронёй (`GameData::reference_with_armor`):
//! в обычных образцовых брони нет, и поворачиваться там незачем.
//!
//! Враги почти везде молчат (`HoldFire`): угроза от режима не зависит,
//! а случайных выбитых модулей так не бывает.

use crate::armor::Armor;
use crate::command::Command;
use crate::fixed::Fixed;
use crate::game_data::{GameData, WeaponId, WeaponStats};
use crate::invariants::check_invariants;
use crate::map::Map;
use crate::modules::Module;
use crate::path_queue::PathRequest;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{THINK_PERIOD_TICKS, aimed_damage, choose_target};
use crate::test_maps::{disable_chase, make_tough};
use crate::threat::face_threats;
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::world_dump::unit_dump;

/// Поворот на 90° по 3° за тик и обдумывание перед ним.
const QUARTER_TURN_TICKS: u32 = 30 + THINK_PERIOD_TICKS;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn east() -> Vec2Fixed {
    point(1, 0)
}

fn north() -> Vec2Fixed {
    point(0, 1)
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

/// Мир, где в (60, 60) стоит свой танк носом на восток. Никто не гибнет
/// и сам не едет.
fn world_with_tank() -> (World, UnitId) {
    let data = GameData::reference_with_armor();
    let mut world = World::with_data(0, Map::new(64, 64), data);
    disable_chase(&mut world);
    make_tough(&mut world);
    let tank = world.create_unit(point(60, 60), UnitKind::Vehicle, Side::First);
    (world, tank)
}

fn quiet_enemy(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    let id = world.create_unit(at, kind, Side::Second);
    unit_mut(world, id).stance = Stance::HoldFire;
    id
}

#[test]
fn standing_tank_turns_its_front_to_the_enemy_and_stays() {
    let (mut world, tank) = world_with_tank();
    let enemy = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    let mut turning_ticks = 0;
    while unit(&world, tank).heading != north() {
        world.step();
        if unit(&world, tank).heading != east() {
            turning_ticks += 1;
        }
        assert!(turning_ticks <= 31, "поворот слишком долгий");
        assert!(
            world.tick.raw() <= 2 * QUARTER_TURN_TICKS,
            "танк не повернулся"
        );
    }
    // 90° по 3° за тик; последний градус порог прощает.
    assert!((29..=31).contains(&turning_ticks), "{turning_ticks}");
    assert_eq!(unit(&world, tank).threat, Some(enemy));
    assert_eq!(unit(&world, tank).position, point(60, 60));
    match unit(&world, tank).state {
        UnitState::Attacking { target, reason } => {
            assert_eq!(target, enemy);
            let post = point(60, 60);
            assert_eq!(reason, AttackReason::OnGuard { post });
        }
        other => panic!("танк должен стрелять: {other:?}"),
    }
}

#[test]
fn turret_keeps_its_ordered_target_while_the_hull_faces_the_threat() {
    let (mut world, tank) = world_with_tank();
    let threat = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, point(60, 30), UnitKind::Infantry);
    let units = vec![tank];
    world.schedule_command(world.tick, Command::Attack { units, target });
    steps(&mut world, 2 * QUARTER_TURN_TICKS);

    assert_eq!(unit(&world, tank).threat, Some(threat));
    assert_eq!(unit(&world, tank).heading, north());
    assert_eq!(unit(&world, tank).aim, point(0, -1));
    let reason = AttackReason::Ordered;
    let expected = UnitState::Attacking { target, reason };
    assert_eq!(unit(&world, tank).state, expected);
}

#[test]
fn stances_do_not_forbid_turning() {
    for stance in [
        Stance::Defensive,
        Stance::HoldPosition,
        Stance::HoldFire,
        Stance::Aggressive,
    ] {
        let (mut world, tank) = world_with_tank();
        unit_mut(&mut world, tank).stance = stance;
        quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
        steps(&mut world, QUARTER_TURN_TICKS);
        assert_eq!(unit(&world, tank).heading, north(), "{stance:?}");
        assert_eq!(unit(&world, tank).position, point(60, 60), "{stance:?}");
    }
}

#[test]
fn driving_tank_has_no_threat_and_turns_after_arrival() {
    let (mut world, tank) = world_with_tank();
    quiet_enemy(&mut world, point(70, 90), UnitKind::Vehicle);
    steps(&mut world, QUARTER_TURN_TICKS);
    assert!(unit(&world, tank).threat.is_some());

    let target = point(90, 60);
    world.schedule_command(world.tick, Command::MoveTo { unit: tank, target });
    world.step();
    assert_eq!(unit(&world, tank).threat, None);
    while !unit(&world, tank).path.is_empty() {
        assert_eq!(unit(&world, tank).threat, None);
        world.step();
    }
    assert_eq!(unit(&world, tank).position, target);
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    let to_enemy = (point(70, 90) - target).normalize().expect("не ноль");
    assert_eq!(unit(&world, tank).heading, to_enemy);
}

#[test]
fn tank_waiting_for_its_path_does_not_turn() {
    let (mut world, tank) = world_with_tank();
    quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    world.step();
    world.path_queue.add(PathRequest {
        unit: tank,
        target: point(90, 60),
        after: Vec::new(),
    });
    let grid = SpatialGrid::build(&world.map, &world.units);
    for _ in 0..THINK_PERIOD_TICKS {
        face_threats(&mut world, &grid);
        assert_eq!(unit(&world, tank).threat, None);
        world.tick = world.tick.next();
    }
}

#[test]
fn tank_without_tracks_waits_for_the_repair() {
    let (mut world, tank) = world_with_tank();
    unit_mut(&mut world, tank)
        .modules
        .break_module(Module::Tracks, 50);
    quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    steps(&mut world, 49);
    assert_eq!(unit(&world, tank).heading, east());
    steps(&mut world, 1 + QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, north());
}

#[test]
fn unit_whose_front_is_no_stronger_does_not_turn() {
    // Танк без брони.
    let (mut world, tank) = world_with_tank();
    world.game_data.vehicle.armor = Armor::NONE;
    quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, east());
    assert_eq!(unit(&world, tank).threat, None);

    // Пехота: целится корпусом, угрозы у неё нет.
    let (mut world, _) = world_with_tank();
    let soldier = world.create_unit(point(20, 20), UnitKind::Infantry, Side::First);
    quiet_enemy(&mut world, point(20, 30), UnitKind::Vehicle);
    steps(&mut world, THINK_PERIOD_TICKS);
    assert_eq!(unit(&world, soldier).threat, None);
}

#[test]
fn unit_without_a_turret_aims_with_its_hull_and_ignores_threats() {
    let (mut world, tank) = world_with_tank();
    world.game_data.vehicle.turret = None;
    quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, point(60, 30), UnitKind::Infantry);
    let units = vec![tank];
    world.schedule_command(world.tick, Command::Attack { units, target });
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, point(0, -1));
    assert_eq!(unit(&world, tank).threat, None);
}

/// Угроза танка через одно обдумывание.
fn threat_after_a_thought(world: &mut World, tank: UnitId) -> Option<UnitId> {
    steps(world, THINK_PERIOD_TICKS);
    unit(world, tank).threat
}

#[test]
fn nearer_tank_is_the_main_threat_and_rifles_are_none() {
    let (mut world, tank) = world_with_tank();
    quiet_enemy(&mut world, point(60, 65), UnitKind::Infantry);
    assert_eq!(threat_after_a_thought(&mut world, tank), None);

    let far = quiet_enemy(&mut world, point(60, 95), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), Some(far));
    // Намного ближе: перевешивает и поправку за нынешнюю угрозу.
    let near = quiet_enemy(&mut world, point(60, 50), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), Some(near));
}

#[test]
fn slightly_nearer_enemy_does_not_replace_the_threat() {
    let (mut world, tank) = world_with_tank();
    let first = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), Some(first));
    quiet_enemy(&mut world, point(60, 32), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), Some(first));
}

#[test]
fn enemy_out_of_its_own_range_is_no_threat() {
    let (mut world, tank) = world_with_tank();
    // Дальность пушки 40. Дальнобойное оружие есть в списке, но ни у кого
    // из стоящих здесь: радиус поиска по нему, а угрозы от него нет.
    world.game_data.weapons.push(WeaponStats {
        range: Fixed::from_int(50),
        ..world.game_data.weapons[1]
    });
    quiet_enemy(&mut world, point(60, 101), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), None);

    world.game_data.vehicle.weapon = Some(WeaponId(2));
    assert!(threat_after_a_thought(&mut world, tank).is_some());
}

#[test]
fn enemy_with_a_broken_gun_is_no_threat_until_repaired() {
    let (mut world, tank) = world_with_tank();
    let enemy = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    unit_mut(&mut world, enemy)
        .modules
        .break_module(Module::Gun, 60);
    steps(&mut world, 50);
    assert_eq!(unit(&world, tank).threat, None);
    assert_eq!(unit(&world, tank).heading, east());
    steps(&mut world, 20);
    assert_eq!(unit(&world, tank).threat, Some(enemy));
}

#[test]
fn enemy_that_pierces_the_front_is_not_worth_turning_to() {
    let (mut world, tank) = world_with_tank();
    world.game_data.weapons[1].penetration = 150;
    quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), None);
}

#[test]
fn two_equal_enemies_do_not_make_the_tank_spin() {
    let (mut world, tank) = world_with_tank();
    let first = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    quiet_enemy(&mut world, point(60, 30), UnitKind::Vehicle);
    assert_eq!(threat_after_a_thought(&mut world, tank), Some(first));
    for _ in 0..300 {
        world.step();
        assert_eq!(unit(&world, tank).threat, Some(first), "{:?}", world.tick);
    }
    assert_eq!(unit(&world, tank).heading, north());
}

#[test]
fn lost_threat_is_replaced_or_the_hull_stays() {
    let (mut world, tank) = world_with_tank();
    let first = quiet_enemy(&mut world, point(60, 80), UnitKind::Vehicle);
    let second = quiet_enemy(&mut world, point(60, 25), UnitKind::Vehicle);
    steps(&mut world, QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, north());

    world.units.mark_for_removal(first);
    steps(&mut world, 1 + THINK_PERIOD_TICKS);
    assert_eq!(unit(&world, tank).threat, Some(second));
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, point(0, -1));

    world.units.mark_for_removal(second);
    steps(&mut world, 1 + 2 * THINK_PERIOD_TICKS);
    assert_eq!(unit(&world, tank).threat, None);
    assert_eq!(unit(&world, tank).heading, point(0, -1));
}

fn choice(world: &World, shooter: UnitId) -> Option<UnitId> {
    let grid = SpatialGrid::build(&world.map, &world.units);
    choose_target(world, &grid, &aimed_damage(world), unit(world, shooter))
}

#[test]
fn tank_prefers_an_exposed_tank_to_harmless_infantry() {
    let data = GameData::reference_with_armor();
    let mut world = World::with_data(0, Map::new(64, 64), data);
    let tank = world.create_unit(point(60, 60), UnitKind::Vehicle, Side::First);
    quiet_enemy(&mut world, point(60, 80), UnitKind::Infantry);
    // Носом на восток: к нашему танку бортом.
    let exposed = quiet_enemy(&mut world, point(60, 40), UnitKind::Vehicle);
    assert_eq!(choice(&world, tank), Some(exposed));
}

#[test]
fn enemy_with_a_broken_gun_is_a_worse_target() {
    let data = GameData::reference_with_armor();
    let mut world = World::with_data(0, Map::new(64, 64), data);
    let tank = world.create_unit(point(60, 60), UnitKind::Vehicle, Side::First);
    let disarmed = quiet_enemy(&mut world, point(60, 80), UnitKind::Vehicle);
    let armed = quiet_enemy(&mut world, point(60, 40), UnitKind::Vehicle);
    assert_eq!(choice(&world, tank), Some(disarmed));
    unit_mut(&mut world, disarmed)
        .modules
        .break_module(Module::Gun, 100);
    assert_eq!(choice(&world, tank), Some(armed));
}

#[test]
fn hash_and_dump_depend_on_the_threat() {
    let (mut world, tank) = world_with_tank();
    let enemy = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    let before = world.hash();
    assert!(!unit_dump(&world, unit(&world, tank)).contains("threat"));

    unit_mut(&mut world, tank).threat = Some(enemy);
    let with_enemy = world.hash();
    assert_ne!(with_enemy, before);
    assert!(unit_dump(&world, unit(&world, tank)).contains("\nthreat "));

    for other in [
        UnitId {
            index: enemy.index + 1,
            ..enemy
        },
        UnitId {
            generation: enemy.generation + 1,
            ..enemy
        },
    ] {
        unit_mut(&mut world, tank).threat = Some(other);
        assert_ne!(world.hash(), with_enemy);
    }
}

#[test]
#[should_panic(expected = "unit has a threat but may not turn to it")]
fn driving_unit_with_a_threat_breaks_the_invariants() {
    let (mut world, tank) = world_with_tank();
    let tank_unit = unit_mut(&mut world, tank);
    tank_unit.threat = Some(tank);
    tank_unit.path = vec![point(90, 60)];
    tank_unit.state = UnitState::Moving;
    check_invariants(&world);
}
