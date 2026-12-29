//! Тесты остова: где он появляется и что делают те, чьи планы он
//! нарушил.
//!
//! Отдельный файл, как `death_tests.rs`: проверяется работа нескольких
//! модулей вместе, через `step()`. В обычную сборку модуль не входит.

use crate::command::Command;
use crate::damage::apply_damage;
use crate::fixed::Fixed;
use crate::group_request::{GroupMember, GroupRequest};
use crate::map::{CellCoord, Map};
use crate::path_queue::{PathRequest, Waiting, process_with_budget};
use crate::tick::Tick;
use crate::unit::{AttackReason, Side, UNIT_RADIUS, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::wall_push::body_fits;
use crate::world::World;
use crate::wreck::{Wreck, leave_wrecks};
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Две точки в разных углах клетки (10, 30), почти на расстоянии касания:
/// столкновение не вытолкнет из неё никого.
fn corners_of_a_cell() -> (Vec2Fixed, Vec2Fixed) {
    let tenths = |x, y| Vec2Fixed::new(Fixed::from_ratio(x, 10), Fixed::from_ratio(y, 10));
    (tenths(203, 603), tenths(217, 617))
}

fn cell(x: u32, y: u32) -> CellCoord {
    CellCoord { x, y }
}

fn flat_world() -> World {
    World::new(0, Map::new(64, 64))
}

/// Свой юнит: все тесты, кроме погони и боя, обходятся без врагов.
fn spawn(world: &mut World, kind: UnitKind, x: i32, y: i32) -> UnitId {
    world.create_unit(point(x, y), kind, Side::First)
}

fn step_many(world: &mut World, ticks: u32) {
    for _ in 0..ticks {
        world.step();
    }
}

/// Убивает юнита: остов появится в конце ближайшего шага.
fn kill(world: &mut World, id: UnitId) {
    apply_damage(world, id, u32::MAX);
}

fn position(world: &World, id: UnitId) -> Vec2Fixed {
    world.units.get(id).expect("жив").position
}

/// Юнит стоит без дела, и корпус не задевает стен и остовов.
fn assert_stands_freely(world: &World, id: UnitId) {
    let unit = world.units.get(id).expect("жив");
    assert!(unit.path.is_empty(), "{unit:?}");
    assert!(matches!(unit.state, UnitState::Standing { .. }), "{unit:?}");
    assert!(
        body_fits(&world.map, unit.position, UNIT_RADIUS),
        "{unit:?}"
    );
}

#[test]
fn dead_vehicle_leaves_a_wreck_in_its_cell() {
    let mut world = flat_world();
    let tank = spawn(&mut world, UnitKind::Vehicle, 21, 61);
    let heading = Vec2Fixed::new(Fixed::ZERO, Fixed::ONE);
    world.units.get_mut(tank).expect("есть").heading = heading;
    kill(&mut world, tank);
    // До конца тика карта прежняя.
    assert!(world.map.is_passable(cell(10, 30)));
    world.step();

    let expected = Wreck {
        cell: cell(10, 30),
        heading,
        disappears_at: Tick::from_raw(world.game_data.wreck_ticks),
    };
    assert_eq!(world.wrecks, vec![expected]);
    // Непроходимой стала ровно одна клетка.
    let mut map = Map::new(64, 64);
    map.set_passable(cell(10, 30), false);
    assert_eq!(world.map, map);
    // Остов один и лежит на месте.
    step_many(&mut world, 100);
    assert_eq!(world.wrecks.len(), 1);
    assert_eq!(world.map, map);
}

#[test]
fn infantry_and_removed_vehicle_leave_no_wreck() {
    let mut world = flat_world();
    let soldier = spawn(&mut world, UnitKind::Infantry, 21, 61);
    // Убран из мира, но не убит: здоровье цело.
    let removed = spawn(&mut world, UnitKind::Vehicle, 41, 61);
    world.units.mark_for_removal(removed);
    kill(&mut world, soldier);
    world.step();
    assert!(world.units.is_empty());
    assert!(world.wrecks.is_empty());
    assert_eq!(world.map, Map::new(64, 64));
}

#[test]
fn second_wreck_in_a_cell_and_wreck_outside_the_map_are_skipped() {
    let mut world = flat_world();
    let (low, high) = corners_of_a_cell();
    for place in [low, high, point(-5, 3)] {
        let tank = world.create_unit(place, UnitKind::Vehicle, Side::First);
        kill(&mut world, tank);
    }
    world.step();
    assert!(world.units.is_empty());
    assert_eq!(world.wrecks.len(), 1);
}

#[test]
fn unit_drives_around_a_wreck_on_its_way() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = flat_world();
        let driver = spawn(&mut world, kind, 21, 61);
        let tank = spawn(&mut world, UnitKind::Vehicle, 61, 61);
        let target = point(101, 61);
        let go = Command::MoveTo {
            unit: driver,
            target,
        };
        world.schedule_command(world.tick, go);
        step_many(&mut world, 30);
        kill(&mut world, tank);
        step_many(&mut world, 600);
        assert_eq!(position(&world, driver), target, "{kind:?}");
        assert_stands_freely(&world, driver);
    }
}

#[test]
fn wreck_on_a_turning_point_does_not_cancel_the_order() {
    let mut world = flat_world();
    let driver = spawn(&mut world, UnitKind::Infantry, 21, 21);
    let tank = spawn(&mut world, UnitKind::Vehicle, 61, 61);
    // Стена не даёт увидеть конец пути раньше поворота.
    for y in 0..30 {
        world.map.set_passable(cell(32, y), false);
    }
    let path = vec![point(61, 61), point(101, 21)];
    let unit = world.units.get_mut(driver).expect("есть");
    unit.drive_along(path);
    kill(&mut world, tank);
    step_many(&mut world, 900);
    assert_eq!(position(&world, driver), point(101, 21));
}

#[test]
fn wreck_on_the_destination_moves_it_aside() {
    let mut world = flat_world();
    let tank = spawn(&mut world, UnitKind::Vehicle, 61, 61);
    let single = spawn(&mut world, UnitKind::Infantry, 21, 21);
    let mut group = Vec::new();
    for number in 0..9 {
        group.push(spawn(&mut world, UnitKind::Infantry, 21, 41 + 3 * number));
    }
    let go = Command::MoveTo {
        unit: single,
        target: point(61, 61),
    };
    let go_group = Command::MoveGroup {
        units: group.clone(),
        target: point(61, 61),
    };
    world.schedule_command(world.tick, go);
    world.schedule_command(world.tick, go_group);
    step_many(&mut world, 30);
    kill(&mut world, tank);
    step_many(&mut world, 900);
    group.push(single);
    for id in group {
        assert_stands_freely(&world, id);
        // Доехали, а не бросили приказ по дороге.
        let distance = (position(&world, id) - point(61, 61)).length();
        assert!(distance < Fixed::from_int(10), "{id:?}: {distance:?}");
    }
}

#[test]
fn unit_inside_a_new_wreck_gets_out() {
    let mut world = flat_world();
    let (low, high) = corners_of_a_cell();
    let tank = world.create_unit(low, UnitKind::Vehicle, Side::First);
    let neighbour = world.create_unit(high, UnitKind::Infantry, Side::First);
    kill(&mut world, tank);
    world.step();
    let inside = world.map.cell_at(position(&world, neighbour));
    assert_eq!(inside, Some(world.wrecks[0].cell), "сосед в клетке остова");
    step_many(&mut world, 60);
    assert_stands_freely(&world, neighbour);
}

#[test]
fn post_under_a_wreck_moves_aside() {
    let mut world = flat_world();
    let tank = spawn(&mut world, UnitKind::Vehicle, 61, 61);
    // Пост занят остовом, а сам юнит далеко: его оттуда вытеснили.
    let guard = spawn(&mut world, UnitKind::Infantry, 70, 61);
    let post = point(61, 61);
    world.units.get_mut(guard).expect("есть").state = UnitState::Standing { post };
    kill(&mut world, tank);
    step_many(&mut world, 200);
    assert_stands_freely(&world, guard);
    let distance = (position(&world, guard) - post).length();
    assert!(distance < Fixed::from_int(4), "{distance:?}");
}

/// Стена поперёк карты с проходом в четыре клетки у верхнего края:
/// поиск обходит полкарты и за один тик не кончается.
fn walled_world(first_open: u32) -> World {
    let mut map = Map::new(64, 64);
    for y in 0..first_open {
        map.set_passable(cell(32, y), false);
    }
    World::new(0, map)
}

#[test]
fn search_in_progress_takes_the_new_wreck_into_account() {
    for is_group in [false, true] {
        let mut world = walled_world(60);
        let first = spawn(&mut world, UnitKind::Infantry, 11, 21);
        let second = spawn(&mut world, UnitKind::Infantry, 11, 26);
        // Стоит в ближней клетке прохода: через неё шёл бы путь.
        let tank = spawn(&mut world, UnitKind::Vehicle, 65, 121);
        let units = vec![first, second];
        let target = point(101, 21);
        if is_group {
            world.schedule_command(world.tick, Command::MoveGroup { units, target });
        } else {
            for unit in units {
                world.schedule_command(world.tick, Command::MoveTo { unit, target });
            }
        }
        world.step();
        assert!(world.path_queue.active_search_expanded().is_some());
        kill(&mut world, tank);
        world.step();
        let mut checked = 0;
        for _ in 0..1500 {
            world.step();
            for id in [first, second] {
                for path_point in &world.units.get(id).expect("жив").path {
                    let path_cell = world.map.cell_at(*path_point).expect("на карте");
                    assert!(world.map.is_passable(path_cell), "точка пути в остове");
                    checked += 1;
                }
            }
        }
        assert!(checked > 0);
        for id in [first, second] {
            assert_stands_freely(&world, id);
            assert!(position(&world, id).x > Fixed::from_int(95), "{id:?}");
        }
    }
}

#[test]
fn wreck_in_the_only_passage_stops_the_unit() {
    let mut world = walled_world(63);
    let driver = spawn(&mut world, UnitKind::Infantry, 41, 101);
    let tank = spawn(&mut world, UnitKind::Vehicle, 65, 127);
    let go = Command::MoveTo {
        unit: driver,
        target: point(101, 101),
    };
    world.schedule_command(world.tick, go);
    step_many(&mut world, 30);
    assert!(!world.units.get(driver).expect("жив").path.is_empty());
    kill(&mut world, tank);
    step_many(&mut world, 600);
    assert_stands_freely(&world, driver);
    assert!(position(&world, driver).x < Fixed::from_int(64));
    assert!(world.path_queue.is_empty());
}

#[test]
fn enemy_inside_a_wreck_can_still_be_chased() {
    let mut world = flat_world();
    world.game_data.infantry.weapon = None;
    let enemy = world.create_unit(point(101, 61), UnitKind::Infantry, Side::Second);
    let hunter = spawn(&mut world, UnitKind::Vehicle, 21, 61);
    // Клетка под врагом закрыта: он стоит в остове.
    world.map.set_passable(cell(50, 30), false);
    let attack = Command::Attack {
        units: vec![hunter],
        target: enemy,
    };
    world.schedule_command(world.tick, attack);
    step_many(&mut world, 60);
    let expected = UnitState::Attacking {
        target: enemy,
        reason: AttackReason::Ordered,
    };
    assert_eq!(world.units.get(hunter).expect("жив").state, expected);
    assert!(position(&world, hunter).x > Fixed::from_int(30));
}

/// Машина в центре клетки (30, 30), точка (61, 61), уже убита. Дальше
/// тесты зовут `leave_wrecks` сами: за целый шаг остальные системы успели
/// бы изменить то, что проверяется.
fn world_with_dying_tank() -> World {
    let mut world = flat_world();
    let tank = spawn(&mut world, UnitKind::Vehicle, 61, 61);
    kill(&mut world, tank);
    world
}

/// Место свободно и недалеко от клетки остова.
fn assert_moved_aside(world: &World, place: Vec2Fixed) {
    assert!(body_fits(&world.map, place, UNIT_RADIUS), "{place:?}");
    let distance = (place - point(61, 61)).length();
    assert!(distance < Fixed::from_int(4), "{distance:?}");
}

#[test]
fn places_remembered_by_fighting_units_move_aside() {
    let mut world = world_with_dying_tank();
    let enemy = world.create_unit(point(21, 21), UnitKind::Infantry, Side::Second);
    let under = point(61, 61);
    let far = point(65, 61);
    let mut units = Vec::new();
    for reason in [
        AttackReason::OnTheMove { goal: under },
        AttackReason::OnGuard { post: under },
        AttackReason::OnTheMove { goal: far },
        AttackReason::OnGuard { post: far },
    ] {
        let id = spawn(&mut world, UnitKind::Infantry, 30, 21);
        let target = enemy;
        world.units.get_mut(id).expect("есть").state = UnitState::Attacking { target, reason };
        units.push(id);
    }
    leave_wrecks(&mut world);

    let mut places = Vec::new();
    for id in units {
        match world.units.get(id).expect("жив").state {
            UnitState::Attacking { reason, .. } => match reason {
                AttackReason::OnTheMove { goal: place } | AttackReason::OnGuard { post: place } => {
                    places.push(place);
                }
                AttackReason::Ordered => panic!("причина изменилась"),
            },
            other => panic!("состояние изменилось: {other:?}"),
        }
    }
    assert_moved_aside(&world, places[0]);
    assert_moved_aside(&world, places[1]);
    // Далёкие от остова точки не тронуты.
    assert_eq!(&places[2..], &[far, far]);
}

#[test]
fn waiting_requests_are_corrected_and_the_search_starts_again() {
    let mut world = world_with_dying_tank();
    let under = point(61, 61);
    let far = point(101, 61);
    let mut units = Vec::new();
    for number in 0..4 {
        units.push(spawn(&mut world, UnitKind::Infantry, 5, 5 + 3 * number));
    }
    // Три личных запроса: остов на потерянной точке, посередине остатка
    // и в самом конце.
    for (unit, target, after) in [
        (units[0], under, vec![far]),
        (units[1], point(41, 41), vec![under, far]),
        (units[2], point(41, 41), vec![under]),
    ] {
        world.path_queue.add(PathRequest {
            unit,
            target,
            after,
        });
    }
    world.path_queue.add_group(GroupRequest {
        target: under,
        members: vec![GroupMember {
            unit: units[3],
            place: under,
        }],
    });
    // Десять клеток: поиск начат, но не окончен.
    process_with_budget(&mut world, 10);
    assert_eq!(world.path_queue.active_search_expanded(), Some(10));

    leave_wrecks(&mut world);

    assert_eq!(world.path_queue.active_search_expanded(), None);
    let requests = world.path_queue.requests();
    let single = |number: usize| match &requests[number] {
        Waiting::Unit(request) => (request.target, request.after.clone()),
        Waiting::Group(_) => panic!("запрос {number} личный"),
    };
    assert_eq!(single(0), (far, vec![]));
    assert_eq!(single(1), (point(41, 41), vec![far]));
    let (target, after) = single(2);
    assert_eq!(target, point(41, 41));
    assert_eq!(after.len(), 1);
    assert_moved_aside(&world, after[0]);
    match &requests[3] {
        Waiting::Group(group) => {
            assert_moved_aside(&world, group.target);
            assert_moved_aside(&world, group.members[0].place);
        }
        Waiting::Unit(_) => panic!("последний запрос групповой"),
    }
}

/// Случайный бой техники в тесноте. Инварианты, в том числе «остов лежит
/// на непроходимой клетке», проверяет каждый `step()`.
fn battle(members: &[(i32, i32, bool, u32)]) -> (World, usize) {
    let mut world = World::new(9, Map::new(32, 32));
    let mut units = Vec::new();
    for &(x, y, is_second, health) in members {
        let side = if is_second { Side::Second } else { Side::First };
        let id = world.create_unit(point(x, y), UnitKind::Vehicle, side);
        world.units.get_mut(id).expect("есть").health = health;
        units.push(id);
    }
    let target = point(32, 32);
    world.schedule_command(world.tick, Command::AttackMove { units, target });
    let mut wreck_cells: Vec<CellCoord> = Vec::new();
    for _ in 0..400 {
        // Где машины погибнут, видно из событий шага.
        world.step();
        for event in &world.events {
            if let crate::event::WorldEvent::Died(died) = event {
                let died_in = world.map.cell_at(died.position).expect("на карте");
                assert!(!world.map.is_passable(died_in));
                if !wreck_cells.contains(&died_in) {
                    wreck_cells.push(died_in);
                }
            }
        }
    }
    (world, wreck_cells.len())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn every_dead_vehicle_blocks_its_cell(
        members in prop::collection::vec(
            (10i32..54, 10i32..54, any::<bool>(), 1u32..=150), 2..20,
        ),
    ) {
        let (world, wreck_cells) = battle(&members);
        prop_assert_eq!(world.wrecks.len(), wreck_cells);
        let (again, _) = battle(&members);
        prop_assert_eq!(world.hash(), again.hash());
    }
}
