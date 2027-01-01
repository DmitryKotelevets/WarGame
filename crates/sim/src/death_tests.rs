//! Тесты гибели: кто исчезает, когда, и что делают остальные.
//!
//! Отдельный файл по той же причине, что `combat_tests.rs`: проверяется
//! работа нескольких модулей вместе, через `step()`. В обычную сборку
//! модуль не входит.

use crate::command::Command;
use crate::damage::apply_damage;
use crate::event::{Died, Hit, WorldEvent};
use crate::map::{CellCoord, Map};
use crate::target_choice::THINK_PERIOD_TICKS;
use crate::unit::{AttackReason, Side, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Мир, где вид `unarmed` безоружен: он только цель и в ответ не стреляет.
fn world_with_unarmed(unarmed: UnitKind) -> World {
    let mut world = World::new(0, Map::new(64, 64));
    match unarmed {
        UnitKind::Infantry => world.game_data.infantry.weapon = None,
        UnitKind::Vehicle => world.game_data.vehicle.weapon = None,
        UnitKind::Artillery => world.game_data.artillery.weapon = None,
    }
    world
}

fn set_health(world: &mut World, id: UnitId, health: u32) {
    world.units.get_mut(id).expect("юнит есть").health = health;
}

fn state(world: &World, id: UnitId) -> UnitState {
    world.units.get(id).expect("юнит жив").state
}

fn is_alive(world: &World, id: UnitId) -> bool {
    world.units.get(id).is_some()
}

fn died(world: &World) -> Vec<Died> {
    let mut found = Vec::new();
    for event in &world.events {
        match event {
            WorldEvent::Died(died) => found.push(*died),
            WorldEvent::Shot(_)
            | WorldEvent::Hit(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_) => {}
        }
    }
    found
}

fn hits(world: &World) -> Vec<Hit> {
    let mut found = Vec::new();
    for event in &world.events {
        match event {
            WorldEvent::Hit(hit) => found.push(*hit),
            WorldEvent::Shot(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_)
            | WorldEvent::Died(_) => {}
        }
    }
    found
}

fn order_attack(world: &mut World, units: Vec<UnitId>, target: UnitId) {
    world.schedule_command(world.tick, Command::Attack { units, target });
}

/// Шагает, пока `id` не погибнет.
fn step_until_dead(world: &mut World, id: UnitId) {
    for _ in 0..600 {
        world.step();
        if !is_alive(world, id) {
            return;
        }
    }
    panic!("{id:?} жив после 600 тиков");
}

#[test]
fn unit_dies_only_when_health_is_gone() {
    for (damage, health_left) in [(0, 40), (15, 25), (39, 1)] {
        let mut world = World::new(0, Map::new(64, 64));
        let id = world.create_unit(point(20, 60), UnitKind::Infantry, Side::First);
        apply_damage(&mut world, id, damage);
        assert!(world.events.is_empty());
        world.step();
        let unit = world.units.get(id).expect("жив");
        assert_eq!(unit.health, health_left, "урон {damage}");
    }
    for damage in [40, 41, u32::MAX] {
        let mut world = World::new(0, Map::new(64, 64));
        let id = world.create_unit(point(20, 60), UnitKind::Infantry, Side::First);
        apply_damage(&mut world, id, damage);
        let expected = Died {
            unit: id,
            kind: UnitKind::Infantry,
            position: point(20, 60),
        };
        assert_eq!(died(&world), vec![expected], "урон {damage}");
        // До конца тика погибший ещё в мире.
        assert!(is_alive(&world, id));
        world.step();
        assert!(!is_alive(&world, id), "урон {damage}");

        // Ячейка та же, поколение другое: старый номер нового не найдёт.
        let next = world.create_unit(point(20, 60), UnitKind::Infantry, Side::First);
        assert_eq!(next.index, id.index);
        assert_ne!(next, id);
        assert!(!is_alive(&world, id));
    }
}

#[test]
fn two_hits_in_one_tick_kill_once() {
    let mut world = world_with_unarmed(UnitKind::Vehicle);
    // Все в одной точке: вплотную винтовка не промахивается.
    let target = world.create_unit(point(20, 60), UnitKind::Vehicle, Side::Second);
    let first = world.create_unit(point(20, 60), UnitKind::Infantry, Side::First);
    let second = world.create_unit(point(20, 60), UnitKind::Infantry, Side::First);
    set_health(&mut world, target, 5);
    order_attack(&mut world, vec![first, second], target);

    world.step();

    assert_eq!(hits(&world).len(), 2);
    assert_eq!(died(&world).len(), 1);
    assert_eq!(died(&world)[0].unit, target);
    assert!(!is_alive(&world, target));
    // Событие стоит сразу за попаданием, которое убило.
    assert!(matches!(world.events[2], WorldEvent::Hit(_)));
    assert!(matches!(world.events[3], WorldEvent::Died(_)));
    world.step();
    assert!(died(&world).is_empty());
}

#[test]
fn guard_takes_the_next_enemy_after_a_kill() {
    let mut world = world_with_unarmed(UnitKind::Vehicle);
    let guard = world.create_unit(point(40, 40), UnitKind::Infantry, Side::First);
    let near = world.create_unit(point(45, 40), UnitKind::Vehicle, Side::Second);
    // В стороне: прямо за первым его закрыл бы остов.
    let far = world.create_unit(point(60, 30), UnitKind::Vehicle, Side::Second);
    set_health(&mut world, near, 5);
    step_until_dead(&mut world, near);
    for _ in 0..THINK_PERIOD_TICKS {
        world.step();
    }
    let post = point(40, 40);
    let expected = UnitState::Attacking {
        target: far,
        reason: AttackReason::OnGuard { post },
    };
    assert_eq!(state(&world, guard), expected);
}

#[test]
fn attack_move_goes_on_after_a_kill() {
    let mut world = world_with_unarmed(UnitKind::Vehicle);
    let attacker = world.create_unit(point(10, 40), UnitKind::Infantry, Side::First);
    let enemy = world.create_unit(point(50, 50), UnitKind::Vehicle, Side::Second);
    set_health(&mut world, enemy, 10);
    let goal = point(100, 40);
    let go = Command::AttackMove {
        units: vec![attacker],
        target: goal,
    };
    world.schedule_command(world.tick, go);
    step_until_dead(&mut world, enemy);
    for _ in 0..500 {
        world.step();
    }
    assert_eq!(state(&world, attacker), UnitState::Standing { post: goal });
    assert_eq!(world.units.get(attacker).expect("жив").position, goal);
}

#[test]
fn ordered_attacker_stands_after_a_kill_and_then_chooses_itself() {
    let mut world = world_with_unarmed(UnitKind::Vehicle);
    let attacker = world.create_unit(point(10, 40), UnitKind::Infantry, Side::First);
    let ordered = world.create_unit(point(60, 40), UnitKind::Vehicle, Side::Second);
    let other = world.create_unit(point(60, 50), UnitKind::Vehicle, Side::Second);
    set_health(&mut world, ordered, 10);
    order_attack(&mut world, vec![attacker], ordered);
    step_until_dead(&mut world, ordered);

    let post = world.units.get(attacker).expect("жив").position;
    let mut was_standing = false;
    for _ in 0..=THINK_PERIOD_TICKS {
        world.step();
        was_standing |= state(&world, attacker) == UnitState::Standing { post };
    }
    assert!(was_standing);
    let expected = UnitState::Attacking {
        target: other,
        reason: AttackReason::OnGuard { post },
    };
    assert_eq!(state(&world, attacker), expected);
}

#[test]
fn shell_flies_on_when_its_target_and_its_shooter_are_dead() {
    let mut world = world_with_unarmed(UnitKind::Infantry);
    let shooter = world.create_unit(point(20, 60), UnitKind::Vehicle, Side::First);
    let target = world.create_unit(point(50, 60), UnitKind::Infantry, Side::Second);
    let behind = world.create_unit(point(58, 60), UnitKind::Infantry, Side::Second);
    order_attack(&mut world, vec![shooter], target);
    world.step();
    assert_eq!(world.shells.len(), 1);
    apply_damage(&mut world, shooter, 300);
    apply_damage(&mut world, target, 40);

    let mut seen = Vec::new();
    while !world.shells.is_empty() {
        world.step();
        seen.extend(hits(&world));
    }
    assert!(!is_alive(&world, shooter) && !is_alive(&world, target));
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].shooter, seen[0].target), (shooter, behind));
    assert!(!is_alive(&world, behind));
}

#[test]
fn death_while_waiting_for_a_path_does_not_stop_the_others() {
    // Стена поперёк карты с проходом у верхнего края: поиск обходит
    // полкарты и за один тик не кончается.
    let mut map = Map::new(64, 64);
    for y in 0..60 {
        map.set_passable(CellCoord { x: 32, y }, false);
    }
    let mut world = World::new(0, map);
    let mut units = Vec::new();
    for number in 0..5 {
        units.push(world.create_unit(point(10, 20 + 5 * number), UnitKind::Infantry, Side::First));
    }
    // Трое едут группой, двое по личным приказам, следом за ней в очереди.
    let group = Command::MoveGroup {
        units: units[..3].to_vec(),
        target: point(100, 100),
    };
    world.schedule_command(world.tick, group);
    for (unit, y) in [(units[3], 20), (units[4], 30)] {
        let target = point(100, y);
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }
    world.step();
    let waiting = world.path_queue.waiting_units();
    for victim in [units[0], units[3]] {
        assert!(waiting.contains(&victim), "{victim:?} уже получил путь");
        apply_damage(&mut world, victim, 40);
    }
    for _ in 0..1500 {
        world.step();
    }
    assert!(!is_alive(&world, units[0]) && !is_alive(&world, units[3]));
    assert!(world.path_queue.is_empty());
    for survivor in [units[1], units[2], units[4]] {
        let unit = world.units.get(survivor).expect("жив");
        assert!(unit.path.is_empty());
        assert!(unit.position.x > crate::fixed::Fixed::from_int(90));
    }
}

/// Бой по списку: место, техника ли, вторая ли сторона, здоровье. Все идут
/// с атакой в центр. Ответ: мир в конце и все погибшие по порядку.
/// Инварианты проверяет каждый `step()`: тесты идут в отладочной сборке.
fn battle(members: &[(i32, i32, bool, bool, u32)]) -> (World, Vec<UnitId>) {
    let mut world = World::new(9, Map::new(64, 64));
    let mut units = Vec::new();
    for &(x, y, is_vehicle, is_second, health) in members {
        let kind = if is_vehicle {
            UnitKind::Vehicle
        } else {
            UnitKind::Infantry
        };
        let side = if is_second { Side::Second } else { Side::First };
        let id = world.create_unit(point(x, y), kind, side);
        set_health(&mut world, id, health);
        units.push(id);
    }
    let target = point(64, 64);
    world.schedule_command(world.tick, Command::AttackMove { units, target });
    let mut dead = Vec::new();
    for _ in 0..300 {
        world.step();
        for death in died(&world) {
            assert!(!is_alive(&world, death.unit), "погиб, но не исчез");
            dead.push(death.unit);
        }
    }
    (world, dead)
}

proptest! {
    // Прогон боя дольше обычного теста, поэтому случаев меньше 256.
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn everyone_who_vanished_died_once(
        members in prop::collection::vec(
            (40i32..90, 40i32..90, any::<bool>(), any::<bool>(), 1u32..=40), 2..20,
        ),
    ) {
        let (world, mut dead) = battle(&members);
        prop_assert_eq!(world.units.len() + dead.len(), members.len());
        let count = dead.len();
        dead.sort_by_key(|id| id.index);
        dead.dedup();
        prop_assert_eq!(dead.len(), count);

        let (again, _) = battle(&members);
        prop_assert_eq!(world.hash(), again.hash());
    }
}
