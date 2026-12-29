//! Тесты режимов «держать позицию» и «не открывать огонь».
//!
//! Правила лежат в разных модулях (`enemy_hold.rs`, `blocked_stop.rs`,
//! `attack.rs`), а проверяются вместе: игроку важно, что делает отряд,
//! а не какой модуль это решил.

use crate::blocked_stop::{PATIENCE_TICKS, stop_blocked_units};
use crate::collision::resolve_collisions;
use crate::command::Command;
use crate::fixed::Fixed;
use crate::map::{CellCoord, Map};
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::test_maps::make_tough;
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

const ALL_STANCES: [Stance; 4] = [
    Stance::Defensive,
    Stance::HoldPosition,
    Stance::HoldFire,
    Stance::Aggressive,
];

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Точка в половинах метра.
fn halves(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::new(Fixed::from_ratio(x, 2), Fixed::from_ratio(y, 2))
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

fn order_stance(world: &mut World, units: Vec<UnitId>, stance: Stance) {
    order(world, Command::SetStance { units, stance });
}

fn steps(world: &mut World, count: u32) {
    for _ in 0..count {
        world.step();
    }
}

/// Юнит первой стороны, у которого режим уже задан.
fn spawn(world: &mut World, at: Vec2Fixed, kind: UnitKind, stance: Stance) -> UnitId {
    let id = world.create_unit(at, kind, Side::First);
    world.units.get_mut(id).expect("только что создан").stance = stance;
    id
}

fn drive(world: &mut World, id: UnitId, path: Vec<Vec2Fixed>) {
    world.units.get_mut(id).expect("есть").drive_along(path);
}

/// Один вызов столкновений, без остального шага.
fn collide(world: &mut World) {
    let grid = SpatialGrid::build(&world.map, &world.units);
    resolve_collisions(world, &grid);
}

#[test]
fn moving_friend_takes_the_whole_overlap_from_a_holding_unit() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        for holder_first in [true, false] {
            let mut world = World::new(0, Map::new(32, 32));
            // Расстояние 1, до касания не хватает единицы.
            let hold = |world: &mut World| {
                spawn(
                    world,
                    point(11, 10),
                    UnitKind::Infantry,
                    Stance::HoldPosition,
                )
            };
            let come = |world: &mut World| {
                let id = spawn(world, point(10, 10), kind, Stance::HoldPosition);
                drive(world, id, vec![point(40, 10)]);
                id
            };
            let (holder, mover) = if holder_first {
                let holder = hold(&mut world);
                (holder, come(&mut world))
            } else {
                let mover = come(&mut world);
                (hold(&mut world), mover)
            };
            collide(&mut world);
            assert_eq!(position(&world, holder), point(11, 10), "{kind:?}");
            assert_eq!(position(&world, mover), point(9, 10), "{kind:?}");
        }
    }
}

#[test]
fn only_a_standing_unit_with_the_hold_position_stance_holds() {
    // Режим второго и едет ли он; уступает ли он половину наложения.
    for (stance, moves, yields) in [
        (Stance::Defensive, false, true),
        (Stance::HoldFire, false, true),
        (Stance::HoldPosition, false, false),
        (Stance::HoldPosition, true, true),
    ] {
        let mut world = World::new(0, Map::new(32, 32));
        let mover = spawn(
            &mut world,
            point(10, 10),
            UnitKind::Infantry,
            Stance::Defensive,
        );
        drive(&mut world, mover, vec![point(40, 10)]);
        let other = spawn(&mut world, point(11, 10), UnitKind::Infantry, stance);
        if moves {
            drive(&mut world, other, vec![point(40, 10)]);
        }
        collide(&mut world);
        let is_moved = position(&world, other) != point(11, 10);
        assert_eq!(is_moved, yields, "{stance:?} {moves}");
    }
}

#[test]
fn standing_friend_gives_way_to_a_holding_one_and_two_holding_part_equally() {
    for (second_stance, first_at, second_at) in [
        (Stance::Defensive, halves(20, 20), halves(24, 20)),
        (Stance::HoldPosition, halves(19, 20), halves(23, 20)),
    ] {
        let mut world = World::new(0, Map::new(32, 32));
        let first = spawn(
            &mut world,
            halves(20, 20),
            UnitKind::Infantry,
            Stance::HoldPosition,
        );
        let second = spawn(&mut world, halves(22, 20), UnitKind::Vehicle, second_stance);
        collide(&mut world);
        assert_eq!(position(&world, first), first_at);
        assert_eq!(position(&world, second), second_at);
    }

    // Двое в одной точке расходятся, а не остаются в ней навсегда.
    let mut world = World::new(0, Map::new(32, 32));
    let mut ids = Vec::new();
    for _ in 0..2 {
        let at = point(10, 10);
        ids.push(spawn(
            &mut world,
            at,
            UnitKind::Infantry,
            Stance::HoldPosition,
        ));
    }
    collide(&mut world);
    let gap = (position(&world, ids[0]) - position(&world, ids[1])).length();
    assert_eq!(gap, Fixed::from_int(2));
}

#[test]
fn friends_do_not_press_a_unit_into_a_holding_one() {
    let mut world = World::new(0, Map::new(32, 32));
    let holder = spawn(
        &mut world,
        halves(24, 20),
        UnitKind::Infantry,
        Stance::HoldPosition,
    );
    // Передний касается удерживающего, задний давит на него сзади.
    let front = spawn(
        &mut world,
        halves(20, 20),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    let back = spawn(
        &mut world,
        halves(17, 20),
        UnitKind::Vehicle,
        Stance::Defensive,
    );
    for id in [front, back] {
        drive(&mut world, id, vec![point(40, 10)]);
    }
    collide(&mut world);
    assert_eq!(position(&world, holder), halves(24, 20));
    assert_eq!(position(&world, front), halves(20, 20));
}

/// Шеренга из 20 удерживающих с шагом в `step` половин метра на x = 100
/// и 25 юнитов вида `kind`, которым приказано ехать сквозь неё.
fn line_and_group(step: i32, kind: UnitKind) -> (World, Vec<(UnitId, Vec2Fixed)>, Vec<UnitId>) {
    let mut world = World::new(1, Map::new(96, 64));
    let mut line = Vec::new();
    for number in 0..20 {
        let at = halves(200, 128 - 10 * step + number * step);
        let id = spawn(&mut world, at, UnitKind::Infantry, Stance::HoldPosition);
        line.push((id, at));
    }
    let mut group = Vec::new();
    for number in 0..25 {
        let at = halves(140 + number % 5 * 5, 118 + number / 5 * 5);
        group.push(spawn(&mut world, at, kind, Stance::Defensive));
    }
    let units = group.clone();
    let target = point(140, 64);
    order(&mut world, Command::MoveGroup { units, target });
    (world, line, group)
}

#[test]
fn closed_line_is_neither_moved_nor_crossed_and_the_group_gives_up() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let (mut world, line, group) = line_and_group(5, kind);
        for _ in 0..900 {
            world.step();
            for (id, at) in &line {
                assert_eq!(position(&world, *id), *at, "{kind:?}: строй сдвинут");
            }
        }
        for id in group {
            let unit = unit(&world, id);
            assert!(unit.path.is_empty(), "{kind:?}: всё ещё едет");
            assert!(unit.position.x < Fixed::from_int(100), "{kind:?}: прошёл");
            assert_eq!(unit.group_order, None);
        }
    }
}

#[test]
fn open_line_lets_friends_through_and_is_not_moved() {
    let (mut world, line, group) = line_and_group(8, UnitKind::Infantry);
    steps(&mut world, 900);
    for (id, at) in line {
        assert_eq!(position(&world, id), at);
    }
    for id in group {
        assert!(position(&world, id).x > Fixed::from_int(100));
    }
}

#[test]
fn patience_with_friends_ends_only_near_a_holding_one_of_another_group() {
    // Режим соседа, его приказ, сколько до него метров, сколько точек
    // осталось; сдаётся ли юнит.
    for (stance, neighbour_order, distance, points, gives_up) in [
        (Stance::HoldPosition, None, 5, 1, true),
        (Stance::HoldPosition, Some(8), 5, 1, true),
        (Stance::HoldPosition, Some(7), 5, 1, false),
        (Stance::HoldPosition, None, 8, 1, false),
        (Stance::HoldPosition, None, 5, 2, false),
        (Stance::Defensive, None, 5, 1, false),
        (Stance::HoldFire, None, 5, 1, false),
    ] {
        let mut world = World::new(0, Map::new(32, 32));
        let id = spawn(
            &mut world,
            point(10, 10),
            UnitKind::Infantry,
            Stance::HoldPosition,
        );
        let path = vec![point(30, 10), point(30, 20)][..points].to_vec();
        drive(&mut world, id, path);
        world.units.get_mut(id).expect("есть").group_order = Some(7);
        let at = point(10 + distance, 10);
        let neighbour = spawn(&mut world, at, UnitKind::Infantry, stance);
        world.units.get_mut(neighbour).expect("есть").group_order = neighbour_order;

        // Система зовётся отдельно: юнит не едет, продвижения нет.
        let grid = SpatialGrid::build(&world.map, &world.units);
        for _ in 1..PATIENCE_TICKS {
            stop_blocked_units(&mut world, &grid);
        }
        assert_eq!(unit(&world, id).path.len(), points);
        stop_blocked_units(&mut world, &grid);
        let post = point(10, 10);
        let case = (stance, neighbour_order, distance, points);
        let is_standing = unit(&world, id).state == UnitState::Standing { post };
        assert_eq!(is_standing, gives_up, "{case:?}");
    }

    // У личных приказов номера нет: это не «одна группа».
    let mut world = World::new(0, Map::new(32, 32));
    let hold = Stance::HoldPosition;
    let id = spawn(&mut world, point(10, 10), UnitKind::Infantry, hold);
    drive(&mut world, id, vec![point(30, 10)]);
    spawn(&mut world, point(13, 10), UnitKind::Infantry, hold);
    let grid = SpatialGrid::build(&world.map, &world.units);
    for _ in 0..PATIENCE_TICKS {
        stop_blocked_units(&mut world, &grid);
    }
    assert!(unit(&world, id).path.is_empty());
}

#[test]
fn hundred_holding_units_arrive_and_do_not_lock_themselves_out() {
    // Открытое поле и проход в две клетки.
    for has_gap in [false, true] {
        let mut map = Map::new(96, 64);
        if has_gap {
            for y in 0..64 {
                if y != 31 && y != 32 {
                    map.set_passable(CellCoord { x: 48, y }, false);
                }
            }
        }
        let mut world = World::new(0, map);
        let mut group = Vec::new();
        for number in 0..100 {
            let kind = if number % 3 == 0 {
                UnitKind::Vehicle
            } else {
                UnitKind::Infantry
            };
            let at = halves(20 + number % 10 * 5, 90 + number / 10 * 5);
            group.push(spawn(&mut world, at, kind, Stance::HoldPosition));
        }
        let units = group.clone();
        let target = point(140, 62);
        order(&mut world, Command::MoveGroup { units, target });
        steps(&mut world, 1500);
        for id in group {
            let unit = unit(&world, id);
            assert!(unit.path.is_empty(), "проход {has_gap}: ещё едет");
            assert!(unit.group_order.is_some(), "проход {has_gap}: сдался");
            let distance = (unit.position - target).length();
            assert!(distance < Fixed::from_int(18), "{has_gap}: {distance:?}");
        }
    }
}

#[test]
fn unit_that_does_not_open_fire_ignores_enemies() {
    let mut world = World::new(0, Map::new(64, 64));
    make_tough(&mut world);
    let quiet = spawn(
        &mut world,
        point(40, 40),
        UnitKind::Infantry,
        Stance::HoldFire,
    );
    world.create_unit(point(55, 40), UnitKind::Infantry, Side::Second);
    for _ in 0..30 {
        world.step();
        let post = point(40, 40);
        assert_eq!(unit(&world, quiet).state, UnitState::Standing { post });
    }

    // Идущий с атакой проезжает мимо врага до самой точки приказа.
    let target = point(70, 60);
    let units = vec![quiet];
    order(&mut world, Command::AttackMove { units, target });
    for _ in 0..400 {
        world.step();
        // Ни разу не остановился ради врага и не выстрелил.
        assert!(!matches!(
            unit(&world, quiet).state,
            UnitState::Attacking { .. }
        ));
        assert_eq!(unit(&world, quiet).reload_left, 0);
    }
    assert_eq!(position(&world, quiet), target);
}

#[test]
fn cease_fire_works_in_the_same_tick_but_not_against_an_order() {
    let mut world = World::new(0, Map::new(64, 64));
    make_tough(&mut world);
    let guard = spawn(
        &mut world,
        point(40, 40),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    let walker = spawn(
        &mut world,
        point(40, 44),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    let ordered = spawn(
        &mut world,
        point(40, 48),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    let target = world.create_unit(point(60, 44), UnitKind::Infantry, Side::Second);
    let goal = point(100, 44);
    order(
        &mut world,
        Command::AttackMove {
            units: vec![walker],
            target: goal,
        },
    );
    order(
        &mut world,
        Command::Attack {
            units: vec![ordered],
            target,
        },
    );
    steps(&mut world, 25);
    for id in [guard, walker, ordered] {
        assert!(matches!(
            unit(&world, id).state,
            UnitState::Attacking { .. }
        ));
    }

    let all = vec![guard, walker, ordered];
    order_stance(&mut world, all, Stance::HoldFire);
    world.step();
    let post = point(40, 40);
    assert_eq!(unit(&world, guard).state, UnitState::Standing { post });
    assert_eq!(unit(&world, walker).state, UnitState::AttackMoving);
    let reason = AttackReason::Ordered;
    assert_eq!(
        unit(&world, ordered).state,
        UnitState::Attacking { target, reason }
    );

    // Снова разрешили: стоящий опять замечает врага.
    order_stance(&mut world, vec![guard], Stance::Defensive);
    steps(&mut world, 10);
    assert!(matches!(
        unit(&world, guard).state,
        UnitState::Attacking { .. }
    ));
}

#[test]
fn hold_position_means_the_place_where_the_command_found_the_unit() {
    let here = point(12, 10);
    let post = point(20, 10);
    let target = UnitId {
        index: 1,
        generation: 0,
    };
    let guard = |post| UnitState::Attacking {
        target,
        reason: AttackReason::OnGuard { post },
    };
    let ordered = UnitState::Attacking {
        target,
        reason: AttackReason::Ordered,
    };
    let standing = |post| UnitState::Standing { post };
    // Что юнит делал, что стал делать, остался ли у него путь.
    for (before, path, after, keeps_path) in [
        (standing(post), vec![], standing(here), false),
        (
            UnitState::Returning { post },
            vec![post],
            standing(here),
            false,
        ),
        (guard(post), vec![], guard(here), false),
        (ordered, vec![post], ordered, true),
        (UnitState::Moving, vec![post], UnitState::Moving, true),
        (
            UnitState::AttackMoving,
            vec![post],
            UnitState::AttackMoving,
            true,
        ),
    ] {
        for stance in ALL_STANCES {
            let mut world = World::new(0, Map::new(32, 32));
            let id = spawn(&mut world, here, UnitKind::Infantry, Stance::Defensive);
            let changed = world.units.get_mut(id).expect("есть");
            changed.state = before;
            changed.path = path.clone();
            // Повтор в списке и погибший ничего не портят.
            let units = [id, target, id];
            crate::stance::set_stance(&mut world, &units, stance);
            let unit = unit(&world, id);
            assert_eq!(unit.stance, stance);
            if stance == Stance::HoldPosition {
                assert_eq!(unit.state, after, "{before:?}");
                assert_eq!(!unit.path.is_empty(), keeps_path, "{before:?}");
            } else {
                assert_eq!((unit.state, &unit.path), (before, &path));
            }
        }
    }
}

#[test]
fn returning_unit_told_to_hold_forgets_its_path_request() {
    let mut world = World::new(0, Map::new(32, 32));
    let post = point(20, 10);
    let id = spawn(
        &mut world,
        point(12, 10),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    world.units.get_mut(id).expect("есть").state = UnitState::Returning { post };
    world.path_queue.add(crate::path_queue::PathRequest {
        unit: id,
        target: post,
        after: Vec::new(),
    });
    order_stance(&mut world, vec![id], Stance::HoldPosition);
    // Каждый тик, а не в конце: уехавший по старому запросу вернулся бы.
    for _ in 0..60 {
        world.step();
        assert_eq!(position(&world, id), point(12, 10));
    }
}

#[test]
fn stance_survives_new_orders_and_the_unit_holds_the_new_place() {
    let mut world = World::new(0, Map::new(64, 64));
    let holder = spawn(
        &mut world,
        point(10, 10),
        UnitKind::Infantry,
        Stance::Defensive,
    );
    order_stance(&mut world, vec![holder], Stance::HoldPosition);
    order(
        &mut world,
        Command::MoveTo {
            unit: holder,
            target: point(40, 10),
        },
    );
    steps(&mut world, 200);
    assert_eq!(unit(&world, holder).stance, Stance::HoldPosition);
    assert_eq!(position(&world, holder), point(40, 10));

    // Машина едет прямо в него.
    let vehicle = spawn(
        &mut world,
        point(20, 10),
        UnitKind::Vehicle,
        Stance::Defensive,
    );
    order(
        &mut world,
        Command::MoveTo {
            unit: vehicle,
            target: point(70, 10),
        },
    );
    for _ in 0..400 {
        world.step();
        assert_eq!(position(&world, holder), point(40, 10));
    }
    assert_eq!(position(&world, vehicle), point(70, 10));
}

#[test]
fn hash_depends_on_the_stance_and_on_the_command() {
    let mut hashes = Vec::new();
    for in_queue in [false, true] {
        for stance in ALL_STANCES {
            for number in [0, 1] {
                let mut world = World::new(0, Map::new(8, 8));
                let mut ids = Vec::new();
                for x in [3, 9] {
                    ids.push(world.units.spawn(point(x, 4)));
                }
                if in_queue {
                    order_stance(&mut world, vec![ids[number]], stance);
                } else {
                    world.units.get_mut(ids[number]).expect("есть").stance = stance;
                }
                // Обычный режим у обоих это один и тот же мир.
                if in_queue || stance != Stance::Defensive || number == 0 {
                    hashes.push(world.hash());
                }
            }
        }
    }
    for first in 0..hashes.len() {
        for second in (first + 1)..hashes.len() {
            assert_ne!(hashes[first], hashes[second], "{first} и {second}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Случайный бой, в котором режимы меняются на ходу. Инварианты
    /// проверяет каждый `step()`, а повтор даёт тот же хеш.
    #[test]
    fn random_stances_and_orders_keep_the_invariants(
        members in prop::collection::vec(
            (10i32..54, 10i32..54, any::<bool>(), any::<bool>()), 2..20,
        ),
        orders in prop::collection::vec(
            (0u32..300, 0usize..7, 0usize..20, (5i32..60, 5i32..60)), 1..20,
        ),
    ) {
        let mut hashes = Vec::new();
        for _ in 0..2 {
            let mut world = World::new(3, Map::new(32, 32));
            let mut ids = Vec::new();
            for &(x, y, is_second, is_vehicle) in &members {
                let side = if is_second { Side::Second } else { Side::First };
                let kind = if is_vehicle { UnitKind::Vehicle } else { UnitKind::Infantry };
                ids.push(world.create_unit(point(x, y), kind, side));
            }
            for &(tick, what, from, (x, y)) in &orders {
                // Приказ получают все, начиная с юнита `from`.
                let units = ids[from % ids.len()..].to_vec();
                let target = point(x, y);
                let command = match what {
                    0 => Command::MoveGroup { units, target },
                    1 => Command::AttackMove { units, target },
                    2 => Command::Attack { units, target: ids[0] },
                    number => Command::SetStance { units, stance: ALL_STANCES[number - 3] },
                };
                world.schedule_command(crate::tick::Tick::from_raw(tick), command);
            }
            steps(&mut world, 450);
            hashes.push(world.hash());
        }
        prop_assert_eq!(hashes[0], hashes[1]);
    }
}
