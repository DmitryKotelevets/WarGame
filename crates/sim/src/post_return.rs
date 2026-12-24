//! Возврат на пост: стоящий юнит, которого растолкали, сам едет обратно.
//!
//! Едущий старается объехать стоящих, но в плотном строю толкает их
//! (`collision.rs`). Без возврата строй расползался бы от каждой
//! проезжающей колонны и оставался таким навсегда.
//!
//! Пост (`Unit::post`) это точка, где юнит должен стоять: где он появился
//! или куда приехал. Пока юнит едет по приказу, поста нет. Отсюда три
//! состояния без отдельного поля:
//! - пост есть, путь пуст: стоит;
//! - пост есть, путь не пуст: возвращается;
//! - поста нет: едет по приказу или ждёт путь.
//!
//! Два случая, когда юнит не возвращается:
//! - Рядом кто-то свой едет по приказу. Вернись юнит сразу, он снова встал
//!   бы на дороге той же колонны, и в толпе прибавлялось бы застрявших.
//!   Враг не повод ждать: дорогу ему не уступают (`enemy_hold.rs`),
//!   а в бою он рядом почти всегда, и юнит не вернулся бы никогда.
//! - Пост занят другим. Выталкивать его незачем: они сталкивали бы друг
//!   друга вечно. Пост не забывается, и юнит вернётся, когда место
//!   освободится.
//!
//! Для детерминизма: сначала по позициям начала тика принимаются решения
//! для всех, потом они применяются. Поэтому результат не зависит
//! от порядка обхода.

use crate::fixed::Fixed;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{Unit, UnitId};
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Дальше какого расстояния от поста юнит считается сбитым. Меньший
/// сдвиг на глаз не виден, и ехать ради него незачем.
fn displaced_distance() -> Fixed {
    Fixed::from_ratio(1, 2)
}

/// Ближе какого расстояния к посту не должно быть чужого центра, чтобы
/// пост был свободен. Чуть меньше двух радиусов: сосед, стоящий вплотную,
/// из-за округления бывает на волосок ближе касания, и место от этого
/// занятым не становится.
fn free_distance() -> Fixed {
    Fixed::from_ratio(19, 10)
}

/// В каком радиусе от юнита и от поста никто из своих не должен ехать
/// по приказу, чтобы юнит тронулся обратно. Подобрано замером: без этого правила
/// в толпе застревает больше юнитов, а между 4 и 8 разница мала.
fn quiet_distance() -> Fixed {
    Fixed::from_int(6)
}

/// Что решено для одного юнита в этом тике.
enum Decision {
    /// Ехать обратно на пост, в эту точку.
    GoBack(Vec2Fixed),
    /// Прекратить возвращение: пост заняли.
    Stop,
}

/// Система: отправляет сбитых с места юнитов обратно и останавливает тех,
/// чьё место заняли. В `World::step()` идёт перед движением: юнит трогается
/// уже в этом тике.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn return_to_posts(world: &mut World, grid: &SpatialGrid) {
    // У ждущего путь список точек пуст, как у стоящего. Это бывает
    // и с возвращающимся: дорогу к посту закрыла стена, и он ждёт обход.
    let waiting = world.path_queue.waiting_units();

    // Проход 1: только чтение.
    let mut decisions: Vec<(UnitId, Decision)> = Vec::new();
    for unit in world.units.iter() {
        if waiting.contains(&unit.id) {
            continue;
        }
        if let Some(decision) = decide(&world.units, grid, unit) {
            decisions.push((unit.id, decision));
        }
    }

    // Проход 2: решения применяются.
    for (id, decision) in decisions {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            None => panic!("return_to_posts: {id:?} was in the world a moment ago"),
        };
        match decision {
            // Прямой путь из одной точки. Если до неё не доехать прямо,
            // обход запросит `lost_point.rs`.
            Decision::GoBack(post) => unit.path = vec![post],
            Decision::Stop => unit.path.clear(),
        }
    }
}

/// Решение для одного юнита; `None`: оставить всё как есть.
fn decide(units: &UnitStore, grid: &SpatialGrid, unit: &Unit) -> Option<Decision> {
    // Поста нет: юнит едет по приказу.
    let post = unit.post?;

    let is_returning = !unit.path.is_empty();
    if is_returning {
        // Уже едет: останавливает его только занятый пост. Проезжающих
        // он больше не ждёт, иначе дёргался бы на полдороге.
        return if is_taken(units, grid, unit, post) {
            Some(Decision::Stop)
        } else {
            None
        };
    }

    if (unit.position - post).length() <= displaced_distance() {
        return None;
    }
    if is_taken(units, grid, unit, post)
        || is_busy_around(units, grid, unit, post)
        || is_busy_around(units, grid, unit, unit.position)
    {
        return None;
    }
    Some(Decision::GoBack(post))
}

/// Занят ли пост юнита `unit` кем-то другим.
fn is_taken(units: &UnitStore, grid: &SpatialGrid, unit: &Unit, post: Vec2Fixed) -> bool {
    for id in grid.units_in_radius(post, free_distance()) {
        // Сетка отдаёт и тех, кто ровно на границе; они пост не занимают.
        if id != unit.id && (living(units, id).position - post).length() < free_distance() {
            return true;
        }
    }
    false
}

/// Едет ли рядом с точкой по приказу кто-то одной стороны с `unit`. Другие
/// возвращающиеся не считаются: иначе сбитые ждали бы друг друга.
fn is_busy_around(units: &UnitStore, grid: &SpatialGrid, unit: &Unit, centre: Vec2Fixed) -> bool {
    for id in grid.units_in_radius(centre, quiet_distance()) {
        let neighbour = living(units, id);
        if neighbour.side == unit.side && !neighbour.path.is_empty() && neighbour.post.is_none() {
            return true;
        }
    }
    false
}

/// Юнит, который точно есть: номер взят из сетки этого же тика.
fn living(units: &UnitStore, id: UnitId) -> &Unit {
    match units.get(id) {
        Some(unit) => unit,
        None => panic!("return_to_posts: {id:?} is not in the world: the grid is stale"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::fixed::Fixed;
    use crate::map::Map;
    use crate::path_queue::PathRequest;
    use crate::place_swap::swap_places;
    use crate::test_maps::map_from;
    use crate::unit::{Side, Unit, UnitId, UnitKind};
    use crate::vec2::Vec2Fixed;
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

    /// Юнит, которого с поста `post` столкнули в точку `position`.
    fn spawn_displaced(world: &mut World, post: Vec2Fixed, position: Vec2Fixed) -> UnitId {
        let id = world.units.spawn(post);
        place_at(world, id, position);
        id
    }

    fn place_at(world: &mut World, id: UnitId, position: Vec2Fixed) {
        let unit = world.units.get_mut(id).expect("юнит никто не удалял");
        unit.position = position;
    }

    /// Юнит, который едет по приказу из `position` в `target`.
    fn spawn_ordered(world: &mut World, position: Vec2Fixed, target: Vec2Fixed) -> UnitId {
        let id = world.units.spawn(position);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![target];
        unit.post = None;
        id
    }

    /// Один вызов системы, без остального шага.
    fn go_back(world: &mut World) {
        let grid = SpatialGrid::build(&world.map, &world.units);
        return_to_posts(world, &grid);
    }

    #[test]
    fn displaced_unit_comes_back_exactly_to_its_post() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = flat_world();
            let id = world.units.spawn_kind(point(20, 20), kind);
            place_at(&mut world, id, point(18, 21));

            for _ in 0..200 {
                world.step();
            }

            assert_eq!(unit(&world, id).position, point(20, 20), "{kind:?}");
            assert!(unit(&world, id).path.is_empty());
            assert_eq!(unit(&world, id).post, Some(point(20, 20)));
        }
    }

    #[test]
    fn slightly_displaced_unit_stays() {
        let mut world = flat_world();
        let near = Vec2Fixed::new(Fixed::from_ratio(81, 4), Fixed::from_int(20));
        let id = spawn_displaced(&mut world, point(20, 20), near);
        go_back(&mut world);
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn unit_waits_until_its_post_is_free() {
        let mut world = flat_world();
        let id = spawn_displaced(&mut world, point(20, 20), point(20, 23));
        // Чужой стоит в 1 от поста: два корпуса рядом не поместятся.
        let other = world.units.spawn(point(21, 20));

        go_back(&mut world);
        assert!(unit(&world, id).path.is_empty());

        place_at(&mut world, other, point(30, 20));
        go_back(&mut world);
        assert_eq!(unit(&world, id).path, vec![point(20, 20)]);

        // Место заняли, пока юнит ехал: он останавливается, но место
        // помнит.
        place_at(&mut world, other, point(20, 20));
        go_back(&mut world);
        assert!(unit(&world, id).path.is_empty());
        assert_eq!(unit(&world, id).post, Some(point(20, 20)));
    }

    #[test]
    fn unit_waits_while_someone_drives_by() {
        // Едущий рядом с юнитом, рядом с постом и далеко от обоих.
        for (driver_at, waits) in [
            (point(20, 29), true),
            (point(20, 15), true),
            (point(40, 40), false),
        ] {
            let mut world = flat_world();
            let id = spawn_displaced(&mut world, point(20, 20), point(20, 24));
            spawn_ordered(&mut world, driver_at, point(50, 50));
            go_back(&mut world);
            assert_eq!(unit(&world, id).path.is_empty(), waits, "{driver_at:?}");
        }
    }

    #[test]
    fn passing_enemy_is_no_reason_to_wait() {
        let mut world = flat_world();
        let id = spawn_displaced(&mut world, point(20, 20), point(20, 24));
        let driver = spawn_ordered(&mut world, point(20, 29), point(50, 50));
        let unit_of_driver = world.units.get_mut(driver).expect("юнит только что создан");
        unit_of_driver.side = Side::Second;

        go_back(&mut world);

        assert_eq!(unit(&world, id).path, vec![point(20, 20)]);
    }

    #[test]
    fn two_returning_units_do_not_wait_for_each_other() {
        let mut world = flat_world();
        let first = spawn_displaced(&mut world, point(20, 20), point(20, 23));
        go_back(&mut world);
        assert!(!unit(&world, first).path.is_empty());

        // Первый уже едет обратно; второму рядом с ним это не мешает.
        let second = spawn_displaced(&mut world, point(24, 20), point(24, 23));
        go_back(&mut world);
        assert!(!unit(&world, first).path.is_empty());
        assert!(!unit(&world, second).path.is_empty());
    }

    #[test]
    fn unit_comes_back_around_a_wall() {
        // Стена это столбец клеток x от 8 до 10; проход внизу, y < 4.
        let map = map_from(&[
            "....#.....",
            "....#.....",
            "....#.....",
            "....#.....",
            "....#.....",
            "..........",
            "..........",
        ]);
        let mut world = World::new(0, map);
        let id = spawn_displaced(&mut world, point(12, 10), point(6, 10));

        for _ in 0..300 {
            world.step();
        }

        assert_eq!(unit(&world, id).position, point(12, 10));
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn orders_clear_the_post_and_arrival_sets_it() {
        let mut world = flat_world();
        let mut ids = Vec::new();
        for number in 0..3 {
            let position = point(10 + number * 6, 10);
            ids.push(world.units.spawn(position));
            // Пост нового юнита это точка, где он появился.
            assert_eq!(unit(&world, ids[number as usize]).post, Some(position));
        }
        let single = Command::MoveTo {
            unit: ids[0],
            target: point(10, 20),
        };
        let group = Command::MoveGroup {
            units: vec![ids[1], ids[2]],
            target: point(30, 30),
        };
        world.schedule_command(world.tick, single);
        world.schedule_command(world.tick, group);
        world.step();
        for id in &ids {
            assert_eq!(unit(&world, *id).post, None);
        }

        for _ in 0..300 {
            world.step();
        }
        assert_eq!(unit(&world, ids[0]).post, Some(point(10, 20)));
        for id in &ids {
            let unit = unit(&world, *id);
            assert!(unit.path.is_empty());
            assert_eq!(unit.post, Some(unit.position));
        }
    }

    #[test]
    fn swap_of_places_clears_both_posts() {
        let mut world = flat_world();
        let mover = spawn_ordered(&mut world, point(10, 10), point(20, 10));
        let stander = world.units.spawn(point(12, 10));
        for id in [mover, stander] {
            let unit = world.units.get_mut(id).expect("юнит только что создан");
            unit.group_order = Some(0);
        }

        let grid = SpatialGrid::build(&world.map, &world.units);
        swap_places(&mut world, &grid);

        // Стоявший уезжает на новое место: старый пост ему больше
        // не нужен, иначе он вернулся бы.
        assert_eq!(unit(&world, stander).path, vec![point(20, 10)]);
        assert_eq!(unit(&world, stander).post, None);
        assert_eq!(unit(&world, mover).post, None);
    }

    #[test]
    fn unit_waiting_for_a_path_is_left_alone() {
        let mut world = flat_world();
        let id = spawn_displaced(&mut world, point(20, 20), point(20, 25));
        world.path_queue.add(PathRequest {
            unit: id,
            target: point(20, 20),
            after: Vec::new(),
        });
        go_back(&mut world);
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn units_on_the_posts_of_each_other_stay_still() {
        let mut world = flat_world();
        let first = spawn_displaced(&mut world, point(20, 20), point(23, 20));
        let second = spawn_displaced(&mut world, point(23, 20), point(20, 20));
        for _ in 0..100 {
            world.step();
            for id in [first, second] {
                assert!(unit(&world, id).path.is_empty());
            }
        }
        assert_eq!(unit(&world, first).position, point(23, 20));
        assert_eq!(unit(&world, second).position, point(20, 20));
    }

    #[test]
    fn hash_depends_on_the_post() {
        let world_with = |post: Option<Vec2Fixed>| {
            let mut world = flat_world();
            let id = world.units.spawn(point(10, 10));
            let unit = world.units.get_mut(id).expect("юнит только что создан");
            unit.post = post;
            world.hash()
        };
        assert_ne!(world_with(None), world_with(Some(point(0, 0))));
        assert_ne!(world_with(Some(point(1, 2))), world_with(Some(point(2, 1))));
    }

    proptest! {
        /// Те же юниты, созданные в обратном порядке, принимают те же
        /// решения.
        #[test]
        fn decisions_do_not_depend_on_unit_order(
            members in prop::collection::vec(
                ((0i32..24, 0i32..24), (0i32..24, 0i32..24), 0u8..6),
                1..12,
            ),
        ) {
            let build = |order: &[usize]| {
                let mut world = flat_world();
                let mut ids = vec![None; members.len()];
                for &number in order {
                    let ((x, y), (post_x, post_y), role) = members[number];
                    // Каждый шестой едет по приказу, остальные стоят.
                    let id = if role == 0 {
                        spawn_ordered(&mut world, point(x, y), point(60, 60))
                    } else {
                        spawn_displaced(&mut world, point(post_x, post_y), point(x, y))
                    };
                    ids[number] = Some(id);
                }
                go_back(&mut world);
                let mut paths = Vec::new();
                for id in ids {
                    let id = id.expect("номер каждого юнита записан");
                    paths.push(unit(&world, id).path.clone());
                }
                paths
            };
            let forward: Vec<usize> = (0..members.len()).collect();
            let backward: Vec<usize> = (0..members.len()).rev().collect();
            prop_assert_eq!(build(&forward), build(&backward));
        }
    }
}
