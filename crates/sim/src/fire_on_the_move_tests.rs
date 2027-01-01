//! Тесты стрельбы на ходу (шаг 8.1.1).
//!
//! Правило одно, а работает в пяти модулях: цель выбирает `attack.rs`,
//! башню наводит `turret.rs`, стреляет `firing.rs`, передаёт цель приказу
//! `unit.rs`, а после прибытия `movement.rs`. Поэтому тесты лежат отдельно
//! и гоняют весь `step()`.
//!
//! Враги везде живучие, не стреляют и не едут: проверяется только стрелок.

use crate::command::Command;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::invariants::check_invariants;
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{THINK_PERIOD_TICKS, aimed_damage, choose_target};
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

/// Мир, где в (10, 60) стоит свой юнит вида `kind` и смотрит вдоль x.
fn world_with(kind: UnitKind) -> (World, UnitId) {
    let mut world = World::new(0, Map::new(64, 64));
    disable_chase(&mut world);
    let id = world.create_unit(point(10, 60), kind, Side::First);
    make_tough(&mut world);
    (world, id)
}

fn quiet_enemy(world: &mut World, x: i32, y: i32) -> UnitId {
    let id = world.create_unit(point(x, y), UnitKind::Infantry, Side::Second);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
    order(world, Command::MoveTo { unit, target });
}

fn order_attack(world: &mut World, unit: UnitId, target: UnitId) {
    let units = vec![unit];
    order(world, Command::Attack { units, target });
}

/// Делает шаг. Ответ: в кого в этом тике выстрелил `shooter`.
fn step_and_see(world: &mut World, shooter: UnitId) -> Option<UnitId> {
    world.step();
    for event in &world.events {
        match event {
            WorldEvent::Shot(shot) if shot.shooter == shooter => return Some(shot.target),
            WorldEvent::Shot(_)
            | WorldEvent::Hit(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_)
            | WorldEvent::Died(_) => {}
        }
    }
    None
}

/// Косинус угла между стволом юнита и направлением на `target`.
fn aim_error_cos(world: &World, id: UnitId, target: UnitId) -> Fixed {
    let to_target = (unit(world, target).position - unit(world, id).position)
        .normalize()
        .expect("юниты в разных точках");
    unit(world, id).aim.dot(to_target)
}

/// Угол меньше трёх градусов: шаг поворота образцовой башни.
fn is_on_target(cos: Fixed) -> bool {
    cos > Fixed::from_ratio(998, 1000)
}

#[test]
fn only_a_turret_fires_on_the_move_and_the_road_does_not_change() {
    for (kind, has_turret) in [
        (UnitKind::Vehicle, true),
        (UnitKind::Vehicle, false),
        (UnitKind::Infantry, false),
    ] {
        let (mut world, id) = world_with(kind);
        // Та же поездка без врага.
        let (mut lonely, _) = world_with(kind);
        if !has_turret {
            world.game_data.vehicle.turret = None;
            lonely.game_data.vehicle.turret = None;
        }
        let enemy = quiet_enemy(&mut world, 60, 80);
        let goal = point(115, 60);
        order_move(&mut world, id, goal);
        order_move(&mut lonely, id, goal);

        let mut shots = 0;
        for _ in 0..600 {
            if let Some(target) = step_and_see(&mut world, id) {
                assert_eq!(target, enemy);
                assert!(!unit(&world, id).path.is_empty());
                shots += 1;
            }
            lonely.step();
            let (here, there) = (unit(&world, id), unit(&lonely, id));
            assert_eq!(here.position, there.position);
            assert_eq!(here.heading, there.heading);
            assert_eq!(here.speed, there.speed);
            assert_eq!(here.state, there.state);
        }
        assert_eq!(unit(&world, id).position, goal);
        assert_eq!(unit(&world, id).passing_target, None);
        // Враг на дальности примерно 69 м пути, это 9 секунд.
        if has_turret {
            assert!(shots >= 2, "{shots}");
        } else {
            assert_eq!(shots, 0, "{kind:?}");
        }
    }
}

#[test]
fn hold_fire_works_on_the_move_and_in_the_same_tick() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    quiet_enemy(&mut world, 50, 80);
    order_move(&mut world, id, point(115, 60));
    while step_and_see(&mut world, id).is_none() {
        assert!(world.tick.raw() < 200, "выстрела не было");
    }
    assert!(unit(&world, id).passing_target.is_some());

    let units = vec![id];
    let stance = Stance::HoldFire;
    order(&mut world, Command::SetStance { units, stance });
    // Заряжено: удержать его может только режим.
    world.units.get_mut(id).expect("есть").reload_left = 0;
    for _ in 0..500 {
        assert_eq!(step_and_see(&mut world, id), None);
        assert_eq!(unit(&world, id).passing_target, None);
    }
    assert_eq!(unit(&world, id).position, point(115, 60));
}

#[test]
fn retreating_vehicle_keeps_firing_back_until_the_target_is_out_of_range() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let enemy = quiet_enemy(&mut world, 10, 90);
    order_attack(&mut world, id, enemy);
    // Юнит 0 думает в тиках, кратных десяти. Приказ уйти приходит между
    // ними: цель должна перейти к нему сама, а не выбраться заново.
    for _ in 0..43 {
        world.step();
    }
    assert!(is_on_target(aim_error_cos(&world, id, enemy)));

    // Игрок щёлкает несколько раз подряд: прицел от этого не сбивается.
    let mut shots = 0;
    let mut ticks_out_of_range = 0;
    for tick in 0..400 {
        if tick < 60 && tick % 3 == 0 {
            order_move(&mut world, id, point(115, 60));
        }
        if step_and_see(&mut world, id).is_some() {
            shots += 1;
        }
        let distance = (unit(&world, enemy).position - unit(&world, id).position).length();
        if distance <= Fixed::from_int(40) {
            let cos = aim_error_cos(&world, id, enemy);
            assert!(is_on_target(cos), "тик {tick}: {cos:?}");
        } else {
            ticks_out_of_range += 1;
        }
        // До обдумывания не больше 10 тиков, назад не больше 60.
        if ticks_out_of_range > 70 {
            assert_eq!(unit(&world, id).aim, unit(&world, id).heading);
        }
    }
    assert!(shots >= 1);
    assert!(ticks_out_of_range > 100);
}

#[test]
fn lost_passing_target_is_replaced_at_the_next_thought() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let near = quiet_enemy(&mut world, 30, 70);
    let far = quiet_enemy(&mut world, 45, 80);
    order_move(&mut world, id, point(115, 60));
    for _ in 0..=THINK_PERIOD_TICKS {
        world.step();
    }
    assert_eq!(unit(&world, id).passing_target, Some(near));

    world.units.mark_for_removal(near);
    world.units.remove_marked();
    let mut waited = 0;
    while unit(&world, id).passing_target == Some(near) {
        // Пока новая цель не выбрана, башня стоит.
        let aim = unit(&world, id).aim;
        world.step();
        if unit(&world, id).passing_target == Some(near) {
            assert_eq!(unit(&world, id).aim, aim);
        }
        waited += 1;
        assert!(waited <= THINK_PERIOD_TICKS);
    }
    assert_eq!(unit(&world, id).passing_target, Some(far));
    // Цель ищется не каждый тик: это дорого.
    assert!(waited > 1, "{waited}");
}

#[test]
fn vehicle_that_arrives_with_a_target_goes_on_fighting_from_the_new_post() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let enemy = quiet_enemy(&mut world, 60, 80);
    let post = point(50, 60);
    order_move(&mut world, id, post);
    while !unit(&world, id).path.is_empty() || world.tick.raw() == 0 {
        world.step();
        assert!(world.tick.raw() < 400, "не доехал");
    }
    let reason = AttackReason::OnGuard { post };
    let target = enemy;
    for _ in 0..200 {
        assert_eq!(
            unit(&world, id).state,
            UnitState::Attacking { target, reason }
        );
        assert_eq!(unit(&world, id).passing_target, None);
        assert_eq!(unit(&world, id).position, post);
        assert!(is_on_target(aim_error_cos(&world, id, enemy)));
        world.step();
    }
}

#[test]
fn ordered_attacker_fires_before_it_stops_and_only_at_its_target() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, 110, 60);
    quiet_enemy(&mut world, 40, 80);
    order_attack(&mut world, id, target);
    let mut first_shot_on_the_move = None;
    for _ in 0..600 {
        if let Some(shot_at) = step_and_see(&mut world, id) {
            assert_eq!(shot_at, target);
            let is_moving = !unit(&world, id).path.is_empty();
            first_shot_on_the_move.get_or_insert(is_moving);
        }
        assert_eq!(unit(&world, id).passing_target, None);
    }
    assert_eq!(first_shot_on_the_move, Some(true));
}

#[test]
fn attack_move_still_stops_to_fire() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    quiet_enemy(&mut world, 80, 70);
    let units = vec![id];
    let target = point(115, 60);
    order(&mut world, Command::AttackMove { units, target });
    let mut shots = 0;
    for _ in 0..600 {
        if step_and_see(&mut world, id).is_some() {
            assert!(unit(&world, id).path.is_empty());
            shots += 1;
        }
        assert_eq!(unit(&world, id).passing_target, None);
    }
    assert!(shots >= 2, "{shots}");
}

#[test]
fn passing_target_counts_as_current_and_as_being_finished() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let first = quiet_enemy(&mut world, 30, 60);
    let second = quiet_enemy(&mut world, 10, 81);
    let shooter = world.units.get_mut(id).expect("есть");
    shooter.drive_along(vec![point(50, 60)]);
    let choice = |world: &World| {
        let grid = SpatialGrid::build(&world.map, &world.units);
        choose_target(world, &grid, &aimed_damage(world), unit(world, id))
    };
    assert_eq!(aimed_damage(&world), vec![0, 0, 0]);
    assert_eq!(choice(&world), Some(first));

    // Второй чуть дальше, но в него уже целятся.
    world.units.get_mut(id).expect("есть").passing_target = Some(second);
    assert_eq!(aimed_damage(&world), vec![0, 0, 60]);
    assert_eq!(choice(&world), Some(second));
}

#[test]
fn hash_depends_on_the_passing_target() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    let mut hashes = vec![world.hash()];
    for (index, generation) in [(0, 0), (1, 0), (0, 1)] {
        let target = UnitId { index, generation };
        world.units.get_mut(id).expect("есть").passing_target = Some(target);
        hashes.push(world.hash());
    }
    for first in 0..hashes.len() {
        for second in first + 1..hashes.len() {
            assert_ne!(hashes[first], hashes[second], "{first} и {second}");
        }
    }
}

#[test]
#[should_panic(expected = "has a passing target")]
fn standing_unit_with_a_passing_target_breaks_the_invariants() {
    let (mut world, id) = world_with(UnitKind::Vehicle);
    world.units.get_mut(id).expect("есть").passing_target = Some(id);
    check_invariants(&world);
}

#[test]
#[should_panic(expected = "has a passing target")]
fn unit_without_a_turret_with_a_passing_target_breaks_the_invariants() {
    let (mut world, id) = world_with(UnitKind::Infantry);
    let unit = world.units.get_mut(id).expect("есть");
    unit.drive_along(vec![point(50, 60)]);
    unit.passing_target = Some(id);
    check_invariants(&world);
}
