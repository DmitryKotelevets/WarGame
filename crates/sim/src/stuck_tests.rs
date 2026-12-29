//! Тесты застрявших среди своих: юнит, который долго не продвигается,
//! пропускает промежуточную точку пути (`blocked_stop.rs`).
//!
//! Отдельный файл, как `wreck_tests.rs`: кроме самого правила
//! проверяется, что получается через `step()` вместе с обходом потерянной
//! точки, столкновениями и остовами. В обычную сборку модуль не входит.

use crate::blocked_stop::{PATIENCE_TICKS, Progress, stop_blocked_units};
use crate::command::Command;
use crate::fixed::Fixed;
use crate::map::{CellCoord, Map};
use crate::spatial_grid::SpatialGrid;
use crate::test_maps::map_from;
use crate::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит жив")
}

/// Свой юнит, который уже едет по пути `path`.
fn driving(world: &mut World, kind: UnitKind, at: Vec2Fixed, path: &[Vec2Fixed]) -> UnitId {
    let id = world.create_unit(at, kind, Side::First);
    let unit = world.units.get_mut(id).expect("юнит только что создан");
    unit.drive_along(path.to_vec());
    id
}

/// Зовёт одну систему, без движения: юнит стоит на месте, как прижатый.
fn wait_in_place(world: &mut World, ticks: u32) {
    let grid = SpatialGrid::build(&world.map, &world.units);
    for _ in 0..ticks {
        stop_blocked_units(world, &grid);
    }
}

#[test]
fn unit_stuck_among_friends_skips_one_turning_point_exactly_on_time() {
    let mut world = World::new(0, Map::new(32, 32));
    let path = [point(20, 10), point(20, 20), point(30, 20)];
    let id = driving(&mut world, UnitKind::Infantry, point(10, 10), &path);
    let friend = world.create_unit(point(12, 10), UnitKind::Infantry, Side::First);
    let moving = world.units.get_mut(id).expect("юнит жив");
    moving.state = UnitState::AttackMoving;
    moving.group_order = Some(7);

    wait_in_place(&mut world, PATIENCE_TICKS - 1);
    assert_eq!(unit(&world, id).path, path);
    wait_in_place(&mut world, 1);
    let stuck = unit(&world, id);
    assert_eq!(stuck.path, path[1..]);
    assert_eq!(stuck.progress, Progress::starting_at(point(10, 10)));
    // Приказ остаётся в силе.
    assert_eq!(stuck.state, UnitState::AttackMoving);
    assert_eq!(stuck.group_order, Some(7));
    assert!(unit(&world, friend).path.is_empty());

    // Не помогло: ещё через срок уходит и вторая точка, а последняя,
    // место юнита, остаётся навсегда.
    wait_in_place(&mut world, PATIENCE_TICKS);
    assert_eq!(unit(&world, id).path, path[2..]);
    wait_in_place(&mut world, PATIENCE_TICKS * 3);
    assert_eq!(unit(&world, id).path, path[2..]);
}

#[test]
fn unit_next_to_a_standing_enemy_stops_instead_of_skipping() {
    let mut world = World::new(0, Map::new(32, 32));
    let path = [point(20, 10), point(20, 20)];
    let id = driving(&mut world, UnitKind::Infantry, point(10, 10), &path);
    world.create_unit(point(14, 10), UnitKind::Infantry, Side::Second);

    wait_in_place(&mut world, PATIENCE_TICKS);
    let post = point(10, 10);
    assert_eq!(unit(&world, id).state, UnitState::Standing { post });
    assert!(unit(&world, id).path.is_empty());
}

#[test]
fn unit_that_skipped_a_point_before_a_corner_gets_a_detour_and_arrives() {
    // Стена: x от 2 до 10, y от 2 до 4. Без первой точки прямая ко второй
    // идёт сквозь стену.
    let mut world = World::new(0, map_from(&[".......", ".####..", "......."]));
    let path = [point(11, 1), point(11, 5), point(5, 5)];
    let id = driving(&mut world, UnitKind::Infantry, point(5, 1), &path);
    let stuck = world.units.get_mut(id).expect("юнит жив");
    stuck.progress.ticks = PATIENCE_TICKS - 1;

    world.step();
    assert_eq!(unit(&world, id).path, path[1..]);
    for _ in 0..200 {
        world.step();
        let cell = world.map.cell_at(unit(&world, id).position);
        assert!(world.map.is_passable(cell.expect("юнит на карте")));
    }
    assert_eq!(unit(&world, id).position, point(5, 5));
}

#[test]
fn two_units_pushing_for_the_same_corner_both_arrive() {
    // Обоим нужна точка (49, 63) в проходе между двумя остовами. Они стоят
    // по разные стороны от неё, нос к носу. Расстановки найдены перебором:
    // без пропуска точки обе пары давят друг на друга вечно.
    let cases = [
        (UnitKind::Vehicle, 25, [(193, 246), (199, 255)]),
        (UnitKind::Infantry, 26, [(193, 248), (198, 257)]),
    ];
    for (kind, lower_wreck_x, starts) in cases {
        let mut map = Map::new(64, 64);
        map.set_passable(CellCoord { x: 25, y: 32 }, false);
        let lower = CellCoord {
            x: lower_wreck_x,
            y: 30,
        };
        map.set_passable(lower, false);
        let mut world = World::new(0, map);
        let corner = point(49, 63);
        for ((x, y), goal) in starts.into_iter().zip([point(80, 60), point(80, 64)]) {
            // Старты даны в четвертях метра.
            let start = Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4));
            let id = driving(&mut world, kind, start, &[corner, goal]);
            let unit = world.units.get_mut(id).expect("юнит только что создан");
            unit.heading = (corner - start).normalize().expect("вектор не нулевой");
        }
        for _ in 0..900 {
            world.step();
        }
        for unit in world.units.iter() {
            assert!(unit.path.is_empty(), "{unit:?}");
            assert!(unit.position.x > Fixed::from_int(78), "{unit:?}");
        }
    }
}

/// Бой 60 на 30 с остовами; возвращает, сколько юнитов ещё едет
/// через 100 секунд, когда воевать давно не с кем.
fn still_driving_after_a_battle(seed: i32) -> usize {
    let mut world = World::new(seed as u64, Map::new(64, 64));
    // Остовы лежат весь прогон: когда они исчезают, разъезжаются и те,
    // кого проверяет этот тест.
    world.game_data.wreck_ticks = 100_000;
    let mut attackers = Vec::new();
    let mut defenders = Vec::new();
    for number in 0..60 {
        let (row, column) = (number / 10, number % 10);
        let kind = if number % 3 == 0 {
            UnitKind::Infantry
        } else {
            UnitKind::Vehicle
        };
        let at = point(10 + row * 3 + seed / 10, 48 + column * 3 + seed % 5);
        attackers.push(world.create_unit(at, kind, Side::First));
        if number < 30 {
            let at = point(110 - row * 3, 48 + column * 3 - seed % 10 / 5);
            defenders.push(world.create_unit(at, kind, Side::Second));
        }
    }
    for (units, target) in [(attackers, point(110, 62)), (defenders, point(20, 62))] {
        world.schedule_command(world.tick, Command::AttackMove { units, target });
    }
    for _ in 0..3000 {
        world.step();
    }
    assert!(
        !world.wrecks.is_empty(),
        "бой без остовов ничего не проверяет"
    );
    world.units.iter().filter(|u| !u.path.is_empty()).count()
}

#[test]
fn few_units_are_stuck_among_wrecks_after_a_battle() {
    // Сиды выбраны из черновика: без пропуска точек здесь застревало
    // 3, 5 и 7 юнитов, с ним 2, 0 и 0.
    let stuck: usize = [1, 8, 18]
        .into_iter()
        .map(still_driving_after_a_battle)
        .sum();
    assert!(stuck <= 4, "застряли {stuck}");
}
