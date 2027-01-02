//! Обмен местами в группе: юниты одного приказа не проталкиваются друг
//! сквозь друга, а меняются тем, куда едут.
//!
//! Места строя раздаются в момент приказа (`formation.rs`), а дорога
//! потом всё перемешивает. Юнит, встав на своё место, закрывает дорогу
//! тому, чьё место дальше. Двое едущих встречаются внутри толпы, и каждому
//! нужно место за спиной другого. Объехать соседа в толпе негде,
//! а расталкивание сбивает с мест тех, кто уже встал. Но места строя
//! одинаковы, и неважно, кто какое займёт: пара меняется остатками пути.
//! Стоящий уезжает вперёд, едущий занимает его место.
//!
//! Когда меняться: если сумма квадратов расстояний до мест от этого
//! станет меньше. Квадраты, а не сами расстояния: когда стоящий ровно
//! на дороге, сумма расстояний от обмена не меняется (2 м до него плюс
//! остаток это та же дорога), а сумма квадратов уменьшается. Каждый обмен
//! сумму уменьшает, поэтому одна пара не может меняться туда и обратно,
//! не сдвинувшись с места.
//!
//! Меняются только юниты одного группового приказа
//! (`Unit::group_order`). Иначе чужой стоящий отряд уезжал бы по приказу,
//! который отдан не ему.
//!
//! Стоящий, который держит позицию (`stance.rs`), меняется наравне
//! с другими: место при этом не пустеет. Без обмена такой отряд,
//! которого не растолкать, запирал бы сам себя.
//!
//! Для детерминизма: пары обходятся по номерам юнитов, обмен применяется
//! сразу, и следующая пара видит уже новые места. Результат определён
//! однозначно, но от номеров зависит (в отличие от толчков
//! в `collision.rs`): кому из двух соседей поменяться первым, симметрично
//! не решить. Позиции обмен не меняет.

use crate::fixed::Fixed;
use crate::map::Map;
use crate::movement::skip_clearance;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{UNIT_RADIUS, Unit, UnitId, UnitState};
use crate::vec2::Vec2Fixed;
use crate::wide_way::is_wide_way_clear;
use crate::world::World;

/// Насколько близко должны быть центры соседей: два корпуса вплотную
/// и ещё 1/4. Дальше они друг другу пока не мешают.
fn swap_distance() -> Fixed {
    UNIT_RADIUS + UNIT_RADIUS + Fixed::from_ratio(1, 4)
}

/// На сколько должна уменьшиться сумма квадратов расстояний, чтобы обмен
/// того стоил. Без запаса пара в толчее менялась бы туда и обратно
/// от каждого толчка, а машина каждый раз разворачивалась бы. Число
/// проверено замером: с нулём застрявших в толпе заметно больше.
fn min_gain() -> Fixed {
    Fixed::ONE
}

/// Система: меняет местами соседей по групповому приказу, если так обоим
/// вместе ближе. В `World::step()` идёт перед движением: новый путь
/// действует уже в этом тике.
///
/// `grid` должна быть построена из нынешних позиций юнитов. Позиции
/// обмен не меняет, поэтому после него она остаётся верной.
pub fn swap_places(world: &mut World, grid: &SpatialGrid) {
    // У ждущего путь список точек пуст, как у стоящего, но место у него
    // есть, оно в запросе. Такие в обмене не участвуют.
    let waiting = world.path_queue.waiting_units();

    // Номера выписаны заранее: пока идёт обход `units.iter()`, хранилище
    // занято чтением, и менять юнитов в нём нельзя.
    let mut members: Vec<UnitId> = Vec::new();
    for unit in world.units.iter() {
        if unit.group_order.is_some() && !waiting.contains(&unit.id) {
            members.push(unit.id);
        }
    }

    for first_id in members {
        let position = living(world, first_id).position;
        for second_id in grid.units_in_radius(position, swap_distance()) {
            // Каждая пара проверяется один раз, со стороны меньшего
            // номера. Заодно отбрасывается сам юнит.
            if second_id.index <= first_id.index || waiting.contains(&second_id) {
                continue;
            }
            // Юниты читаются заново для каждой пары: предыдущий обмен
            // мог сменить первому путь.
            let first = living(world, first_id);
            let second = living(world, second_id);
            if !should_swap(&world.map, first, second) {
                continue;
            }

            let first_route = route(first);
            let second_route = route(second);
            // Приказ у группы один, но один из двоих может уже стоять.
            // Поэтому вид приказа узнаётся по тому, кто ещё едет.
            let is_attack_move =
                first.state == UnitState::AttackMoving || second.state == UnitState::AttackMoving;
            let state = if is_attack_move {
                UnitState::AttackMoving
            } else {
                UnitState::Moving
            };
            send_along(world, first_id, second_route, state);
            send_along(world, second_id, first_route, state);
        }
    }
}

/// Стоит ли этой паре соседей меняться.
fn should_swap(map: &Map, first: &Unit, second: &Unit) -> bool {
    // У первого номер приказа есть: юниты без группы в обход не попали.
    // Поэтому равенство номеров значит и то, что второй в группе.
    if first.group_order != second.group_order {
        return false;
    }
    // Атакующий занял позицию у цели и никуда не едет, отдавать ему
    // нечего.
    if is_attacking(first) || is_attacking(second) {
        return false;
    }
    // Без гусеницы на чужое место не уехать, и своё не освободить.
    if !first.can_drive() || !second.can_drive() {
        return false;
    }
    // Двое стоящих друг другу не мешают.
    if first.path.is_empty() && second.path.is_empty() {
        return false;
    }

    let first_place = place(first);
    let second_place = place(second);
    let now = (first_place - first.position).length_squared()
        + (second_place - second.position).length_squared();
    let after_swap = (second_place - first.position).length_squared()
        + (first_place - second.position).length_squared();
    if now - after_swap <= min_gain() {
        return false;
    }

    // Чужой путь проложен не от моей точки. Ехать по нему можно, если его
    // начало видно, с тем же зазором, с каким движение снимает точки.
    is_wide_way_clear(map, first.position, route_start(second), skip_clearance())
        && is_wide_way_clear(map, second.position, route_start(first), skip_clearance())
}

fn is_attacking(unit: &Unit) -> bool {
    match unit.state {
        UnitState::Attacking { .. } => true,
        UnitState::Standing { .. }
        | UnitState::Moving
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving => false,
    }
}

/// Где юнит в итоге встанет: конец пути, а у стоящего там, где стоит.
/// Стоящего могли сбить с его места строя, но помнить то место незачем:
/// меняется то, что он занимает сейчас.
fn place(unit: &Unit) -> Vec2Fixed {
    match unit.destination() {
        Some(destination) => destination,
        None => unit.position,
    }
}

/// Первая точка того, что юнит отдаёт соседу: см. `route`.
fn route_start(unit: &Unit) -> Vec2Fixed {
    match unit.path.first() {
        Some(point) => *point,
        None => unit.position,
    }
}

/// Что юнит отдаёт соседу: остаток пути, а стоящий точку, где стоит.
fn route(unit: &Unit) -> Vec<Vec2Fixed> {
    if unit.path.is_empty() {
        vec![unit.position]
    } else {
        // Копия, а не перенос: юнит здесь открыт только для чтения.
        // Обмен случается редко, а точек в пути единицы.
        unit.path.clone()
    }
}

/// Отправляет юнита по новому пути: теперь его место в конце этого пути,
/// а не там, где он стоял.
fn send_along(world: &mut World, id: UnitId, path: Vec<Vec2Fixed>, state: UnitState) {
    match world.units.get_mut(id) {
        Some(unit) => {
            unit.drive_along(path);
            unit.state = state;
        }
        None => panic!("swap_places: {id:?} was in the world a moment ago"),
    }
}

/// Юнит, который точно есть: номер взят из хранилища или из сетки,
/// построенной в этом же тике.
fn living(world: &World, id: UnitId) -> &Unit {
    match world.units.get(id) {
        Some(unit) => unit,
        None => panic!("swap_places: {id:?} is not in the world: the grid is stale"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::path_queue::PathRequest;
    use crate::test_maps::map_from;
    use crate::unit::UnitKind;
    use proptest::prelude::*;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn flat_world() -> World {
        World::new(0, Map::new(32, 32))
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    /// Юнит группового приказа номер `order` с путём `path`.
    fn spawn_member(
        world: &mut World,
        position: Vec2Fixed,
        order: Option<u32>,
        path: Vec<Vec2Fixed>,
    ) -> UnitId {
        let id = world.units.spawn(position);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.group_order = order;
        unit.path = path;
        id
    }

    /// Один вызов системы, без остального шага.
    fn swap(world: &mut World) {
        let grid = SpatialGrid::build(&world.map, &world.units);
        swap_places(world, &grid);
    }

    #[test]
    fn mover_takes_the_place_of_the_stander_in_its_way() {
        let mut world = flat_world();
        let mover = spawn_member(
            &mut world,
            point(10, 10),
            Some(0),
            vec![point(20, 10), point(20, 20)],
        );
        let stander = spawn_member(&mut world, point(12, 10), Some(0), vec![]);

        swap(&mut world);

        assert_eq!(unit(&world, mover).path, vec![point(12, 10)]);
        // Стоявший получил остаток пути целиком, а не только его конец.
        assert_eq!(
            unit(&world, stander).path,
            vec![point(20, 10), point(20, 20)]
        );
    }

    #[test]
    fn stander_and_mover_both_arrive_after_the_swap() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = flat_world();
            // Вплотную: издали едущий просто объехал бы стоящего.
            let mover = world.units.spawn_kind(point(18, 10), kind);
            let stander = world.units.spawn_kind(point(20, 10), kind);
            for (id, path) in [(mover, vec![point(24, 10)]), (stander, vec![])] {
                let unit = world.units.get_mut(id).expect("юнит только что создан");
                unit.group_order = Some(0);
                if !path.is_empty() {
                    unit.drive_along(path);
                }
            }

            for _ in 0..400 {
                world.step();
            }

            // Заняты те же две точки, но дальняя досталась стоявшему.
            assert_eq!(unit(&world, mover).position, point(20, 10), "{kind:?}");
            assert_eq!(unit(&world, stander).position, point(24, 10), "{kind:?}");
            assert!(unit(&world, mover).path.is_empty());
            assert!(unit(&world, stander).path.is_empty());
        }
    }

    #[test]
    fn swap_keeps_the_kind_of_the_order_and_skips_attackers() {
        for (mover_state, are_attack_moving) in
            [(UnitState::Moving, false), (UnitState::AttackMoving, true)]
        {
            let mut world = flat_world();
            let path = vec![point(20, 10)];
            let mover = spawn_member(&mut world, point(10, 10), Some(0), path);
            let stander = spawn_member(&mut world, point(12, 10), Some(0), vec![]);
            world.units.get_mut(mover).expect("юнит есть").state = mover_state;
            swap(&mut world);
            for id in [mover, stander] {
                let state = unit(&world, id).state;
                assert_eq!(state == UnitState::AttackMoving, are_attack_moving);
                assert_eq!(state == UnitState::Moving, !are_attack_moving);
            }
        }

        // Стоящий занял позицию у цели: его место и дело не меняются.
        let mut world = flat_world();
        let path = vec![point(20, 10)];
        let mover = spawn_member(&mut world, point(10, 10), Some(0), path.clone());
        let stander = spawn_member(&mut world, point(12, 10), Some(0), vec![]);
        world.units.get_mut(stander).expect("юнит есть").state = UnitState::Attacking {
            target: mover,
            reason: crate::unit::AttackReason::Ordered,
        };
        swap(&mut world);
        assert_eq!(unit(&world, mover).path, path);
        assert!(unit(&world, stander).path.is_empty());
    }

    #[test]
    fn two_movers_that_need_places_behind_each_other_swap() {
        let mut world = flat_world();
        let left = spawn_member(&mut world, point(10, 10), Some(0), vec![point(15, 10)]);
        let right = spawn_member(&mut world, point(12, 10), Some(0), vec![point(7, 10)]);

        swap(&mut world);

        assert_eq!(unit(&world, left).path, vec![point(7, 10)]);
        assert_eq!(unit(&world, right).path, vec![point(15, 10)]);
    }

    /// Едущий в (10, 10) с местом за стоящим в (12, 10); у каждого свой
    /// приказ. Поменялись ли они.
    fn mover_and_stander_swap(mover_order: Option<u32>, stander_order: Option<u32>) -> bool {
        let mut world = flat_world();
        let path = vec![point(20, 10)];
        let mover = spawn_member(&mut world, point(10, 10), mover_order, path);
        spawn_member(&mut world, point(12, 10), stander_order, vec![]);
        swap(&mut world);
        unit(&world, mover).path != vec![point(20, 10)]
    }

    #[test]
    fn only_units_of_the_same_group_order_swap() {
        assert!(mover_and_stander_swap(Some(3), Some(3)));
        assert!(!mover_and_stander_swap(Some(3), Some(4)));
        assert!(!mover_and_stander_swap(Some(3), None));
        // `None` это «не в группе», а не общий приказ.
        assert!(!mover_and_stander_swap(None, None));
    }

    #[test]
    fn far_neighbour_does_not_swap() {
        let mut world = flat_world();
        let mover = spawn_member(&mut world, point(10, 10), Some(0), vec![point(20, 10)]);
        spawn_member(&mut world, point(13, 10), Some(0), vec![]);
        swap(&mut world);
        assert_eq!(unit(&world, mover).path, vec![point(20, 10)]);
    }

    #[test]
    fn small_gain_is_not_worth_a_swap() {
        // Соседи через 2, место едущего на `past` дальше стоящего. Квадраты:
        // было (2 + past)², станет 4 + past², выигрыш 4 * past.
        for (past, swaps) in [(Fixed::from_ratio(1, 8), false), (Fixed::ONE, true)] {
            let mut world = flat_world();
            let target = Vec2Fixed::new(Fixed::from_int(12) + past, Fixed::from_int(10));
            let mover = spawn_member(&mut world, point(10, 10), Some(0), vec![target]);
            spawn_member(&mut world, point(12, 10), Some(0), vec![]);
            swap(&mut world);
            assert_eq!(unit(&world, mover).path != vec![target], swaps, "{past:?}");
        }
    }

    #[test]
    fn unit_waiting_for_its_path_does_not_swap() {
        // Оба порядка номеров: ждущий бывает и первым в паре, и вторым.
        for waiting_is_first in [true, false] {
            let mut world = flat_world();
            let mover_path = vec![point(20, 10)];
            // Путь у ждущего пуст, как у стоящего.
            let (waiting, mover) = if waiting_is_first {
                let waiting = spawn_member(&mut world, point(12, 10), Some(0), vec![]);
                let mover = spawn_member(&mut world, point(10, 10), Some(0), mover_path);
                (waiting, mover)
            } else {
                let mover = spawn_member(&mut world, point(10, 10), Some(0), mover_path);
                let waiting = spawn_member(&mut world, point(12, 10), Some(0), vec![]);
                (waiting, mover)
            };
            world.path_queue.add(PathRequest {
                unit: waiting,
                target: point(5, 5),
                after: Vec::new(),
            });

            swap(&mut world);

            assert_eq!(unit(&world, mover).path, vec![point(20, 10)]);
            assert!(unit(&world, waiting).path.is_empty());
        }
    }

    #[test]
    fn wall_between_a_unit_and_the_other_path_forbids_the_swap() {
        // Стена это столбец клеток x от 14 до 16 выше y = 4.
        let map = map_from(&[
            ".......#....",
            ".......#....",
            ".......#....",
            ".......#....",
            "............",
            "............",
        ]);
        // Верхний хочет место внизу, нижний за стеной справа. Верхнему
        // первая точка чужого пути за стеной не видна.
        let upper = (point(11, 8), vec![point(11, 2)]);
        let lower = (point(11, 6), vec![point(20, 9)]);

        // Оба порядка номеров: стена бывает и перед первым в паре,
        // и перед вторым.
        for members in [[&upper, &lower], [&lower, &upper]] {
            // На ровной карте те же двое меняются: дело именно в стене.
            // `clone()`: карта уходит в мир, а нужна обоим проходам.
            for (map, swaps) in [(map.clone(), false), (Map::new(32, 32), true)] {
                let mut world = World::new(0, map);
                let mut ids = Vec::new();
                for (position, path) in members {
                    ids.push(spawn_member(&mut world, *position, Some(0), path.clone()));
                }

                swap(&mut world);

                for (number, id) in ids.iter().enumerate() {
                    let kept = unit(&world, *id).path == members[number].1;
                    assert_eq!(kept, !swaps, "юнит {number}");
                }
            }
        }
    }

    #[test]
    fn orders_mark_their_units() {
        let mut world = flat_world();
        let mut ids = Vec::new();
        for number in 0..5 {
            ids.push(world.units.spawn(point(10 + number * 4, 10)));
        }
        let group = |units: Vec<UnitId>| Command::MoveGroup {
            units,
            target: point(30, 30),
        };
        let first = group(vec![ids[0], ids[1]]);
        let second = group(vec![ids[2], ids[3]]);
        let lonely = group(vec![ids[4]]);
        for command in [first, second, lonely] {
            world.schedule_command(world.tick, command);
        }
        world.step();

        let order = |world: &World, number: usize| unit(world, ids[number]).group_order;
        assert_eq!(order(&world, 0), Some(0));
        assert_eq!(order(&world, 1), Some(0));
        assert_eq!(order(&world, 2), Some(1));
        assert_eq!(order(&world, 3), Some(1));
        // Одному меняться не с кем: номер на него не тратится.
        assert_eq!(order(&world, 4), None);
        assert_eq!(world.next_group_order, 2);

        // Личный приказ выводит юнита из группы.
        let command = Command::MoveTo {
            unit: ids[0],
            target: point(5, 5),
        };
        world.schedule_command(world.tick, command);
        world.step();
        assert_eq!(order(&world, 0), None);
        assert_eq!(order(&world, 1), Some(0));
    }

    #[test]
    fn hash_depends_on_the_group_order() {
        let world_with = |order: Option<u32>, next: u32| {
            let mut world = flat_world();
            spawn_member(&mut world, point(10, 10), order, vec![]);
            world.next_group_order = next;
            world.hash()
        };
        let plain = world_with(None, 0);
        assert_ne!(world_with(Some(0), 0), plain);
        assert_ne!(world_with(Some(1), 0), world_with(Some(0), 0));
        assert_ne!(world_with(None, 1), plain);
    }

    #[test]
    fn hundred_units_arrive_next_to_the_map_edge() {
        let mut world = World::new(0, Map::new(64, 64));
        let mut ids = Vec::new();
        for number in 0..100 {
            let kind = if number % 2 == 0 {
                UnitKind::Vehicle
            } else {
                UnitKind::Infantry
            };
            let position = point(30 + (number % 14) * 3, 60 + (number / 14) * 3);
            ids.push(world.units.spawn_kind(position, kind));
        }
        let command = Command::MoveGroup {
            units: ids,
            target: point(50, 3),
        };
        world.schedule_command(world.tick, command);

        for _ in 0..1500 {
            world.step();
        }

        for unit in world.units.iter() {
            assert!(unit.path.is_empty(), "{:?} не доехал", unit.id);
        }
        assert!(world.path_queue.is_empty());
    }

    proptest! {
        /// Обмен никого не двигает и не теряет мест: набор точек, куда
        /// встанут юниты, прежний. Если он случился, сумма квадратов
        /// расстояний до мест стала меньше.
        #[test]
        fn swap_only_deals_the_same_places_better(
            members in prop::collection::vec(
                ((20i32..44, 20i32..44), prop::option::of((0i32..64, 0i32..64))),
                2..12,
            ),
        ) {
            let mut world = flat_world();
            for ((x, y), target) in &members {
                let mut path = Vec::new();
                if let Some((target_x, target_y)) = target {
                    path.push(point(*target_x, *target_y));
                }
                // Четверти: координаты от 5 до 11, соседи часто рядом.
                let position = Vec2Fixed::new(Fixed::from_ratio(*x, 4), Fixed::from_ratio(*y, 4));
                spawn_member(&mut world, position, Some(0), path);
            }
            let summary = |world: &World| {
                let mut positions = Vec::new();
                let mut places = Vec::new();
                let mut sum = Fixed::ZERO;
                for unit in world.units.iter() {
                    positions.push(unit.position);
                    places.push(place(unit));
                    sum = sum + (place(unit) - unit.position).length_squared();
                }
                (positions, places, sum)
            };

            let (positions_before, mut places_before, sum_before) = summary(&world);
            swap(&mut world);
            let (positions_after, mut places_after, sum_after) = summary(&world);

            prop_assert_eq!(positions_after, positions_before);
            if places_after != places_before {
                prop_assert!(sum_after < sum_before);
            }
            let by_coordinates = |place: &Vec2Fixed| (place.x.raw(), place.y.raw());
            places_before.sort_by_key(by_coordinates);
            places_after.sort_by_key(by_coordinates);
            prop_assert_eq!(places_after, places_before);
        }
    }
}
