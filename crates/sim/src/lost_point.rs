//! Потерянная точка пути: юнит, который её больше не видит, запрашивает
//! обход.
//!
//! Путь проложен так, что из каждой его точки видна следующая
//! (`unit_path.rs`). Но соседи сталкивают юнита с пути, иногда за угол
//! стены, и прямая до ближайшей точки оказывается закрыта. Ехать по ней
//! нельзя: движение не пускает юнита в стену (`movement.rs`), и он стоял
//! бы у угла вечно.
//!
//! Обход ищется только до потерянной точки, а остаток прежнего пути
//! ждёт в запросе (`PathRequest::after`). Искать до конца маршрута было
//! бы проще, но дорого: вытолкнутых в толпе много, маршрут бывает через
//! всю карту, а до потерянной точки обычно несколько клеток.
//!
//! Обход ставится в общую очередь, поэтому предел работы поиска на тик
//! остаётся в силе. Пока запрос ждёт, юнит стоит, как после приказа.

use crate::map::Map;
use crate::path_queue::PathRequest;
use crate::straight_way::is_straight_way_clear;
use crate::unit::Unit;
use crate::world::World;

/// Система: каждому юниту, потерявшему ближайшую точку пути, ставит
/// запрос на обход до неё.
///
/// В `World::step()` идёт перед обслуживанием очереди: если очередь
/// свободна, обход готов в том же тике, и юнит не теряет скорость.
pub fn request_lost_paths(world: &mut World) {
    // `world.map`, `world.units` и `world.path_queue` это разные поля,
    // поэтому с ними можно работать одновременно.
    let map = &world.map;
    for unit in world.units.iter_mut() {
        if !has_lost_its_point(map, unit) {
            continue;
        }
        let target = unit.path.remove(0);
        // `take` забирает остаток пути, а юниту оставляет пустой список:
        // у ждущего юнита пути нет.
        let after = std::mem::take(&mut unit.path);
        world.path_queue.add(PathRequest {
            unit: unit.id,
            target,
            after,
        });
    }
}

/// Не видит ли юнит ни первой точки пути, ни второй. Если видна вторая,
/// обход не нужен: первую снимет само движение (`skip_visible_points`).
/// Оно требует ещё и зазора до стен, а здесь прямая тонкая: у самого
/// угла юнит снимет точку не сразу, а когда отъедет от него.
fn has_lost_its_point(map: &Map, unit: &Unit) -> bool {
    let first = match unit.path.first() {
        Some(first) => *first,
        None => return false,
    };
    match map.cell_at(unit.position) {
        // Из стены юнит выезжает по прямой (решение № 39).
        Some(cell) if !map.is_passable(cell) => return false,
        Some(_) => {}
        // Вне карты сетки нет, юнит едет по прямой.
        None => return false,
    }
    if map.cell_at(first).is_none() {
        return false;
    }
    if is_straight_way_clear(map, unit.position, first) {
        return false;
    }
    match unit.path.get(1) {
        Some(second) => !is_straight_way_clear(map, unit.position, *second),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, apply_commands};
    use crate::fixed::Fixed;
    use crate::map::Map;
    use crate::path_queue::{PATH_CELLS_PER_TICK, PathRequest, Waiting, process_with_budget};
    use crate::test_maps::{map_from, random_map};
    use crate::unit::{UNIT_RADIUS, Unit, UnitId, UnitKind};
    use crate::unit_path::path_for_unit;
    use crate::vec2::Vec2Fixed;
    use crate::wall_push::push_out_of_walls;
    use proptest::prelude::*;

    /// Точка мира из двух целых.
    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Карта 7 на 3 клетки со стеной посередине: x от 2 до 10, y от 2 до 4.
    fn map_with_a_wall() -> Map {
        map_from(&[".......", ".####..", "......."])
    }

    /// Мир, где юнит вида `kind` стоит в точке `position` с путём `path`,
    /// как если бы соседи столкнули его с дороги.
    fn world_with(kind: UnitKind, position: Vec2Fixed, path: &[Vec2Fixed]) -> (World, UnitId) {
        let mut world = World::new(0, map_with_a_wall());
        let id = world.units.spawn_kind(position, kind);
        world
            .units
            .get_mut(id)
            .expect("юнит создан")
            .drive_along(path.to_vec());
        (world, id)
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    /// Стоит ли юнит в непроходимой клетке.
    fn is_in_a_wall(world: &World, id: UnitId) -> bool {
        match world.map.cell_at(unit(world, id).position) {
            Some(cell) => !world.map.is_passable(cell),
            None => false,
        }
    }

    #[test]
    fn unit_that_lost_its_point_asks_for_a_way_to_it_and_keeps_the_rest() {
        let lost = point(5, 5);
        let rest = point(9, 5);
        let (mut world, id) = world_with(UnitKind::Infantry, point(5, 1), &[lost, rest]);

        request_lost_paths(&mut world);
        assert!(unit(&world, id).path.is_empty());
        assert_eq!(
            world.path_queue.requests(),
            &[Waiting::Unit(PathRequest {
                unit: id,
                target: lost,
                after: vec![rest],
            })]
        );

        // Бюджета нет: юнит ждёт, запрос цел.
        process_with_budget(&mut world, 0);
        assert!(unit(&world, id).path.is_empty());
        assert_eq!(world.path_queue.len(), 1);

        process_with_budget(&mut world, PATH_CELLS_PER_TICK);
        let mut expected = path_for_unit(&world.map, point(5, 1), lost).expect("обход есть");
        expected.push(rest);
        assert_eq!(unit(&world, id).path, expected);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn lost_unit_drives_around_the_wall_and_arrives() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let end = point(9, 5);
            let (mut world, id) = world_with(kind, point(5, 1), &[point(5, 5), end]);

            // Очередь свободна: обход готов в том же тике.
            world.step();
            assert!(world.path_queue.is_empty());
            assert!(!unit(&world, id).path.is_empty());

            let mut steps = 0;
            while !unit(&world, id).path.is_empty() {
                world.step();
                assert!(!is_in_a_wall(&world, id), "{kind:?} в стене");
                steps += 1;
                assert!(steps <= 400, "{kind:?} не доехал за 400 шагов");
            }
            assert_eq!(unit(&world, id).position, end);
        }
    }

    #[test]
    fn unit_that_sees_a_point_or_is_off_the_grid_asks_for_nothing() {
        let cases = [
            // Видна первая точка.
            (point(5, 1), vec![point(9, 1), point(5, 5)]),
            // Первая не видна, но видна вторая: движение само её снимет.
            (point(5, 1), vec![point(5, 5), point(9, 1)]),
            // Юнит в стене: он из неё просто выезжает.
            (point(5, 3), vec![point(5, 5)]),
            // Юнит вне карты и точка вне карты: сетки там нет.
            (point(-3, 1), vec![point(5, 5)]),
            (point(5, 1), vec![point(5, 9)]),
            // Пути нет.
            (point(5, 1), vec![]),
        ];
        for (position, path) in cases {
            let (mut world, id) = world_with(UnitKind::Infantry, position, &path);
            request_lost_paths(&mut world);
            assert!(world.path_queue.is_empty(), "{position:?}, {path:?}");
            assert_eq!(unit(&world, id).path, path);
        }
    }

    #[test]
    fn new_order_replaces_the_waiting_detour_with_its_rest() {
        let (mut world, id) =
            world_with(UnitKind::Infantry, point(5, 1), &[point(5, 5), point(9, 5)]);
        request_lost_paths(&mut world);
        assert_eq!(world.path_queue.len(), 1);

        let target = point(9, 1);
        world.schedule_command(world.tick, Command::MoveTo { unit: id, target });
        apply_commands(&mut world);
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);
        assert_eq!(unit(&world, id).path, vec![target]);
        assert!(world.path_queue.is_empty());
    }

    proptest! {
        /// Юнит из любой точки случайной карты доезжает до любой достижимой
        /// и ни разу не оказывается в стене. Без стыковки концов пути он
        /// вечно запрашивал бы один и тот же путь.
        #[test]
        fn lone_infantry_arrives_and_never_enters_a_wall(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            // Точки в восьмых метра; остаток от деления кладёт их в карту.
            from_x in 0i32..1000,
            from_y in 0i32..1000,
            target_x in 0i32..1000,
            target_y in 0i32..1000,
        ) {
            let map = random_map(size_x, size_y, &walls);
            let on_map = |x: i32, y: i32| Vec2Fixed::new(
                Fixed::from_ratio(x % (16 * size_x as i32), 8),
                Fixed::from_ratio(y % (16 * size_y as i32), 8),
            );
            let from = on_map(from_x, from_y);
            // Точка приказа отодвигается от стен на радиус.
            let target = push_out_of_walls(&map, on_map(target_x, target_y), UNIT_RADIUS);
            prop_assume!(map.is_passable(map.cell_at(from).expect("точка на карте")));
            prop_assume!(path_for_unit(&map, from, target).is_some());

            let mut world = World::new(0, map);
            let id = world.units.spawn(from);
            world.schedule_command(world.tick, Command::MoveTo { unit: id, target });
            // Путь не длиннее 144 клеток по 3 метра, шаг 1/4 метра.
            for _ in 0..2000 {
                world.step();
                prop_assert!(!is_in_a_wall(&world, id));
                if unit(&world, id).position == target {
                    break;
                }
            }
            prop_assert_eq!(unit(&world, id).position, target);
        }
    }
}
