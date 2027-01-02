//! Тесты погони: стоящий без приказа сам подъезжает к врагу, но не дальше
//! предела от своего поста.
//!
//! Правила лежат в `pursuit.rs`, `attack.rs`, `blocked_stop.rs`
//! и `post_return.rs`, а проверяются вместе, целыми тиками.
//!
//! Образцовые числа: винтовка бьёт на 30 м, пушка на 40, предел погони 10 м
//! в обычном режиме и 30 в агрессивном. Встаёт юнит на 0,95 дальности,
//! поэтому пехота замечает врага в 38,5 м от поста, агрессивная в 58,5.

use crate::blocked_stop::PATIENCE_TICKS;
use crate::command::Command;
use crate::fixed::Fixed;
use crate::map::{CellCoord, Map};
use crate::stance::Stance;
use crate::target_choice::THINK_PERIOD_TICKS;
use crate::test_maps::make_tough;
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

fn position(world: &World, id: UnitId) -> Vec2Fixed {
    unit(world, id).position
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

fn steps(world: &mut World, count: u32) {
    for _ in 0..count {
        world.step();
    }
}

/// Мир 128 на 128 м без стен, где никто не гибнет.
fn tough_world() -> World {
    let mut world = World::new(0, Map::new(64, 64));
    make_tough(&mut world);
    world
}

/// Юнит первой стороны с режимом `stance`.
fn guard(world: &mut World, at: Vec2Fixed, kind: UnitKind, stance: Stance) -> UnitId {
    let id = world.create_unit(at, kind, Side::First);
    world.units.get_mut(id).expect("только что создан").stance = stance;
    id
}

/// Враг, который стоит и никого не трогает.
fn quiet_enemy(world: &mut World, at: Vec2Fixed) -> UnitId {
    let id = world.create_unit(at, UnitKind::Infantry, Side::Second);
    world.units.get_mut(id).expect("только что создан").stance = Stance::HoldFire;
    id
}

/// Едет ли юнит к врагу сам.
fn is_pursuing(unit: &Unit) -> bool {
    matches!(
        unit.state,
        UnitState::Attacking {
            reason: AttackReason::OnGuard { .. },
            ..
        }
    ) && !unit.path.is_empty()
}

/// Предел погони с запасом на округление.
fn limit(metres: i32) -> Fixed {
    Fixed::from_int(metres) + Fixed::from_ratio(1, 100)
}

/// На каком наибольшем расстоянии от `post` юнит побывал за `count` тиков.
fn farthest(world: &mut World, id: UnitId, post: Vec2Fixed, count: u32) -> Fixed {
    let mut farthest = Fixed::ZERO;
    for _ in 0..count {
        world.step();
        farthest = farthest.max((position(world, id) - post).length());
    }
    farthest
}

#[test]
fn guard_drives_up_shoots_and_returns_exactly_to_its_post() {
    use Stance::{Aggressive, Defensive};
    use UnitKind::{Infantry, Vehicle};
    for (kind, stance, distance, metres) in [
        (Infantry, Defensive, 38, 10),
        (Infantry, Aggressive, 58, 30),
        (Vehicle, Defensive, 47, 10),
        (Vehicle, Aggressive, 67, 30),
    ] {
        let case = format!("{kind:?} {stance:?}");
        let mut world = tough_world();
        let post = point(20, 40);
        let id = guard(&mut world, post, kind, stance);
        let enemy = quiet_enemy(&mut world, point(20 + distance, 40));
        let full_health = unit(&world, enemy).health;

        let away = farthest(&mut world, id, post, 600);
        assert!(away <= limit(metres), "{case}: {away:?}");
        assert!(away > Fixed::from_int(metres - 3), "{case}: {away:?}");
        // Стоит, целится и попадает.
        let reason = AttackReason::OnGuard { post };
        let target = enemy;
        let attacking = UnitState::Attacking { target, reason };
        assert_eq!(unit(&world, id).state, attacking, "{case}");
        assert!(unit(&world, id).path.is_empty(), "{case}");
        assert!(unit(&world, enemy).health < full_health, "{case}");

        world.units.mark_for_removal(enemy);
        steps(&mut world, 600);
        assert_eq!(position(&world, id), post, "{case}");
        assert_eq!(unit(&world, id).state, UnitState::Standing { post });
    }
}

#[test]
fn pursuer_stops_at_the_same_distance_whenever_it_thinks() {
    // Обдумывание раз в 10 тиков, за это время пехотинец проезжает 2,5 м.
    // Встать он должен на 28,5 м, а не там, где застало обдумывание.
    for quarters in 0..12 {
        let mut world = tough_world();
        let post = point(20, 40);
        let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
        let x = Fixed::from_int(70) + Fixed::from_ratio(quarters, 4);
        let enemy = quiet_enemy(&mut world, Vec2Fixed::new(x, Fixed::from_int(40)));
        steps(&mut world, 200);
        assert!(!is_pursuing(unit(&world, id)));
        let gap = (position(&world, enemy) - position(&world, id)).length();
        assert!(gap <= Fixed::from_ratio(57, 2), "{gap:?}");
        assert!(gap >= Fixed::from_int(28), "{gap:?}");
    }
}

#[test]
fn displaced_unit_with_a_zero_limit_returns_without_a_chase() {
    // Враг в 27 м от поста, с него юнит достанет. Но это возвращение,
    // а не погоня.
    let mut world = tough_world();
    world.game_data.defensive_chase = Fixed::ZERO;
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Defensive);
    quiet_enemy(&mut world, point(47, 40));
    world.units.get_mut(id).expect("есть").position = point(12, 40);
    world.step();
    assert_eq!(unit(&world, id).state, UnitState::Returning { post });
}

#[test]
fn enemy_beyond_the_limit_is_left_alone() {
    for (stance, distance) in [(Stance::Defensive, 39), (Stance::Aggressive, 59)] {
        let mut world = tough_world();
        let post = point(20, 40);
        let id = guard(&mut world, post, UnitKind::Infantry, stance);
        quiet_enemy(&mut world, point(20 + distance, 40));
        for _ in 0..60 {
            world.step();
            assert_eq!(unit(&world, id).state, UnitState::Standing { post });
        }
    }
}

#[test]
fn only_the_two_chasing_stances_leave_the_post() {
    /// Что изменить в мире перед проверкой.
    type Change = fn(&mut World);
    let setups: [(&str, Stance, Change); 5] = [
        ("держит позицию", Stance::HoldPosition, |_| {}),
        ("не открывает огонь", Stance::HoldFire, |_| {}),
        ("предел ноль", Stance::Aggressive, |world| {
            world.game_data.aggressive_chase = Fixed::ZERO;
        }),
        ("безоружный", Stance::Aggressive, |world| {
            world.game_data.infantry.weapon = None;
        }),
        ("без урона", Stance::Aggressive, |world| {
            world.game_data.weapons[0].damage = 0;
        }),
    ];
    for (name, stance, change) in setups {
        let mut world = tough_world();
        change(&mut world);
        let post = point(20, 40);
        let id = guard(&mut world, post, UnitKind::Infantry, stance);
        quiet_enemy(&mut world, point(55, 40));
        steps(&mut world, 60);
        assert_eq!(position(&world, id), post, "{name}");
        assert_eq!(unit(&world, id).state, UnitState::Standing { post });
    }
}

#[test]
fn guard_gives_up_an_enemy_that_leaves_and_never_passes_the_limit() {
    let mut world = tough_world();
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Vehicle, Stance::Aggressive);
    let enemy = quiet_enemy(&mut world, point(80, 40));
    // Враг уходит сначала вбок, потом прочь: юнит сворачивает за ним.
    for (tick, target) in [(20, point(75, 80)), (200, point(120, 120))] {
        let unit = enemy;
        world.schedule_command(
            crate::tick::Tick::from_raw(tick),
            Command::MoveTo { unit, target },
        );
    }
    let away = farthest(&mut world, id, post, 900);
    assert!(away > Fixed::from_int(10), "{away:?}");
    assert!(away <= limit(30), "{away:?}");
    assert_eq!(position(&world, id), post);
}

#[test]
fn guard_off_its_post_does_not_twitch_at_the_limit() {
    // Юнита столкнули вбок от поста, враг почти на границе: прямая к нему
    // выходит из круга раньше, чем подпустит на выстрел. Ехать надо
    // в точку внутри круга, и доехать один раз.
    let mut world = tough_world();
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Defensive);
    let enemy = quiet_enemy(&mut world, point(58, 40));
    world.units.get_mut(id).expect("есть").position = point(20, 31);
    let away = farthest(&mut world, id, post, 120);
    assert!(away <= limit(10), "{away:?}");
    let place = position(&world, id);
    for _ in 0..200 {
        world.step();
        assert_eq!(position(&world, id), place);
        let reason = AttackReason::OnGuard { post };
        let target = enemy;
        assert_eq!(
            unit(&world, id).state,
            UnitState::Attacking { target, reason }
        );
    }
}

#[test]
fn enemy_in_range_matters_more_than_a_chase() {
    let mut world = tough_world();
    let post = point(60, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
    let near = quiet_enemy(&mut world, point(60, 69));
    quiet_enemy(&mut world, point(100, 40));
    for _ in 0..200 {
        world.step();
        assert_eq!(position(&world, id), post);
    }
    let reason = AttackReason::OnGuard { post };
    let target = near;
    assert_eq!(
        unit(&world, id).state,
        UnitState::Attacking { target, reason }
    );
}

#[test]
fn nearest_enemy_is_chased_and_equally_near_by_the_smaller_number() {
    for (first, second, expected) in [
        (point(105, 40), point(15, 40), 0),
        (point(110, 40), point(15, 40), 1),
        (point(110, 40), point(10, 40), 0),
    ] {
        let mut world = tough_world();
        let id = guard(
            &mut world,
            point(60, 40),
            UnitKind::Infantry,
            Stance::Aggressive,
        );
        let enemies = [
            quiet_enemy(&mut world, first),
            quiet_enemy(&mut world, second),
        ];
        steps(&mut world, THINK_PERIOD_TICKS);
        match unit(&world, id).state {
            UnitState::Attacking { target, .. } => assert_eq!(target, enemies[expected]),
            other => panic!("{other:?}"),
        }
    }
}

/// Стена поперёк карты на x от 40 до 42, y от 20 до 60.
fn wall_off(world: &mut World) {
    for y in 10..30 {
        world.map.set_passable(CellCoord { x: 20, y }, false);
    }
}

#[test]
fn guard_does_not_go_around_a_wall_but_takes_an_enemy_it_can_reach() {
    let mut world = tough_world();
    wall_off(&mut world);
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
    quiet_enemy(&mut world, point(60, 40));
    steps(&mut world, 60);
    assert_eq!(unit(&world, id).state, UnitState::Standing { post });

    // Этот дальше, но дорога к нему открыта.
    let open = quiet_enemy(&mut world, point(20, 90));
    steps(&mut world, THINK_PERIOD_TICKS + 1);
    assert!(is_pursuing(unit(&world, id)));
    match unit(&world, id).state {
        UnitState::Attacking { target, .. } => assert_eq!(target, open),
        other => panic!("{other:?}"),
    }
}

#[test]
fn wall_that_appears_on_the_way_ends_the_chase() {
    let mut world = tough_world();
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
    quiet_enemy(&mut world, point(75, 40));
    // Не на тике обдумывания: погоню должна прервать проверка между ними.
    steps(&mut world, 43);
    assert!(is_pursuing(unit(&world, id)));
    wall_off(&mut world);
    world.step();
    assert!(!is_pursuing(unit(&world, id)));
    assert!(world.path_queue.is_empty());
    steps(&mut world, 200);
    assert_eq!(position(&world, id), post);
}

#[test]
fn stance_changed_during_a_chase_acts_at_once() {
    for stance in [Stance::HoldPosition, Stance::HoldFire, Stance::Defensive] {
        let mut world = tough_world();
        let post = point(20, 40);
        let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
        quiet_enemy(&mut world, point(77, 40));
        // Не на тике обдумывания: режим действует, не дожидаясь его.
        steps(&mut world, 83);
        assert!(is_pursuing(unit(&world, id)));
        let here = position(&world, id);
        assert!((here - post).length() > Fixed::from_int(12));

        let units = vec![id];
        order(&mut world, Command::SetStance { units, stance });
        world.step();
        match stance {
            Stance::HoldPosition => {
                assert_eq!(position(&world, id), here);
                assert_eq!(unit(&world, id).speed, Fixed::ZERO);
                steps(&mut world, 200);
                assert_eq!(position(&world, id), here);
                let state = UnitState::Standing { post: here };
                assert_eq!(unit(&world, id).state, state);
            }
            Stance::HoldFire | Stance::Defensive | Stance::Aggressive => {
                steps(&mut world, THINK_PERIOD_TICKS);
                assert!(!is_pursuing(unit(&world, id)), "{stance:?}");
                steps(&mut world, 200);
                assert_eq!(position(&world, id), post, "{stance:?}");
            }
        }
    }
}

#[test]
fn returning_unit_answers_an_enemy_in_range_but_does_not_start_a_chase() {
    for (enemy_at, answers) in [(point(60, 65), true), (point(60, 75), false)] {
        let mut world = tough_world();
        let post = point(40, 40);
        let id = guard(
            &mut world,
            point(60, 40),
            UnitKind::Infantry,
            Stance::Aggressive,
        );
        let changed = world.units.get_mut(id).expect("есть");
        changed.state = UnitState::Returning { post };
        changed.path = vec![post];
        let enemy = quiet_enemy(&mut world, enemy_at);
        steps(&mut world, THINK_PERIOD_TICKS);
        if answers {
            let reason = AttackReason::OnGuard { post };
            let target = enemy;
            assert_eq!(
                unit(&world, id).state,
                UnitState::Attacking { target, reason }
            );
            assert!(unit(&world, id).path.is_empty());
        } else {
            assert_eq!(unit(&world, id).state, UnitState::Returning { post });
        }
    }
}

#[test]
fn returning_unit_that_holds_fire_keeps_driving() {
    let mut world = tough_world();
    let post = point(40, 40);
    let id = guard(
        &mut world,
        point(60, 40),
        UnitKind::Infantry,
        Stance::HoldFire,
    );
    quiet_enemy(&mut world, point(60, 50));
    let changed = world.units.get_mut(id).expect("есть");
    changed.state = UnitState::Returning { post };
    changed.path = vec![post];
    for _ in 0..20 {
        world.step();
        assert_eq!(unit(&world, id).state, UnitState::Returning { post });
    }
}

#[test]
fn unit_stuck_in_a_chase_keeps_its_old_post() {
    // Дорогу закрывают свои, которые держат позицию: сомкнутая шеренга.
    let mut world = tough_world();
    let post = point(20, 40);
    for y in 0..40 {
        let at = Vec2Fixed::from_ints(30, 2 * y);
        guard(&mut world, at, UnitKind::Infantry, Stance::HoldPosition);
    }
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
    quiet_enemy(&mut world, point(77, 40));
    let mut gave_up = false;
    for _ in 0..(PATIENCE_TICKS * 4) {
        world.step();
        match unit(&world, id).state {
            UnitState::Standing { post: now } | UnitState::Returning { post: now } => {
                assert_eq!(now, post);
                gave_up |= position(&world, id).x > Fixed::from_int(25);
            }
            UnitState::Attacking { reason, .. } => {
                assert_eq!(reason, AttackReason::OnGuard { post });
            }
            UnitState::Moving | UnitState::AttackMoving | UnitState::TakingCover { .. } => {
                panic!("приказа не было")
            }
        }
    }
    assert!(gave_up);
}

#[test]
fn neighbour_in_a_chase_does_not_delay_the_return() {
    // Соседу ехать мимо поста ещё долго, а сбитый трогается сразу.
    let mut world = tough_world();
    let post = point(40, 40);
    let id = guard(
        &mut world,
        point(42, 40),
        UnitKind::Infantry,
        Stance::HoldFire,
    );
    world.units.get_mut(id).expect("есть").state = UnitState::Standing { post };
    let chaser = guard(
        &mut world,
        point(40, 44),
        UnitKind::Infantry,
        Stance::Aggressive,
    );
    let enemy = quiet_enemy(&mut world, point(97, 44));
    let changed = world.units.get_mut(chaser).expect("есть");
    changed.state = UnitState::Attacking {
        target: enemy,
        reason: AttackReason::OnGuard {
            post: point(40, 44),
        },
    };
    changed.path = vec![point(70, 44)];
    world.step();
    assert!(is_pursuing(unit(&world, chaser)));
    assert_eq!(unit(&world, id).state, UnitState::Returning { post });
}

#[test]
fn new_order_ends_the_chase() {
    let mut world = tough_world();
    let id = guard(
        &mut world,
        point(20, 40),
        UnitKind::Infantry,
        Stance::Aggressive,
    );
    quiet_enemy(&mut world, point(77, 40));
    steps(&mut world, 40);
    assert!(is_pursuing(unit(&world, id)));
    let target = point(20, 100);
    order(&mut world, Command::MoveTo { unit: id, target });
    steps(&mut world, 5);
    assert_eq!(unit(&world, id).state, UnitState::Moving);
    steps(&mut world, 400);
    assert_eq!(position(&world, id), target);
}

#[test]
fn dead_target_ends_the_chase_at_the_next_thought() {
    let mut world = tough_world();
    let post = point(20, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Aggressive);
    let enemy = quiet_enemy(&mut world, point(77, 40));
    steps(&mut world, 40);
    assert!(is_pursuing(unit(&world, id)));
    world.units.mark_for_removal(enemy);
    steps(&mut world, THINK_PERIOD_TICKS + 1);
    assert_eq!(unit(&world, id).state, UnitState::Returning { post });
}

#[test]
fn attack_order_has_no_limit() {
    let mut world = tough_world();
    let post = point(10, 40);
    let id = guard(&mut world, post, UnitKind::Infantry, Stance::Defensive);
    let target = quiet_enemy(&mut world, point(110, 40));
    let units = vec![id];
    order(&mut world, Command::Attack { units, target });
    let away = farthest(&mut world, id, post, 400);
    assert!(away > Fixed::from_int(60), "{away:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Куда бы враг ни ходил и где бы ни стояли стены, конец погони лежит
    /// в круге вокруг поста. Инварианты проверяет каждый `step()`.
    #[test]
    fn chase_never_aims_beyond_the_limit(
        walls in prop::collection::vec((0u32..32, 0u32..32), 0..60),
        guards in prop::collection::vec((4i32..60, 4i32..60, any::<bool>(), any::<bool>()), 1..8),
        enemies in prop::collection::vec((4i32..60, 4i32..60), 1..6),
        walks in prop::collection::vec((0u32..300, 0usize..6, 4i32..60, 4i32..60), 0..12),
    ) {
        let mut map = Map::new(32, 32);
        for (x, y) in walls {
            map.set_passable(CellCoord { x, y }, false);
        }
        let mut world = World::new(5, map);
        // Никто не гибнет: остов сдвигал бы и пост, и конец пути.
        make_tough(&mut world);
        // Короткая дальность: на маленькой карте иначе некого догонять.
        for weapon in &mut world.game_data.weapons {
            weapon.range = Fixed::from_int(8);
            // У гаубицы наименьшая дальность вышла бы больше наибольшей.
            weapon.lob = None;
        }
        for (x, y, is_vehicle, is_aggressive) in guards {
            let kind = if is_vehicle { UnitKind::Vehicle } else { UnitKind::Infantry };
            let stance = if is_aggressive { Stance::Aggressive } else { Stance::Defensive };
            guard(&mut world, point(x, y), kind, stance);
        }
        let mut ids = Vec::new();
        for (x, y) in enemies {
            ids.push(world.create_unit(point(x, y), UnitKind::Vehicle, Side::Second));
        }
        for (tick, number, x, y) in walks {
            let unit = ids[number % ids.len()];
            let target = point(x, y);
            world.schedule_command(crate::tick::Tick::from_raw(tick), Command::MoveTo { unit, target });
        }
        for _ in 0..450 {
            world.step();
            for unit in world.units.iter() {
                if let UnitState::Attacking { reason: AttackReason::OnGuard { post }, .. } = unit.state
                    && let Some(end) = unit.destination()
                {
                    let metres = if unit.stance == Stance::Aggressive { 30 } else { 10 };
                    prop_assert!((end - post).length() <= limit(metres));
                }
            }
        }
    }
}
