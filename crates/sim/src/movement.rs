//! Движение юнитов по пути.
//!
//! У юнита есть путь (`Unit::path`): точки, которые осталось пройти.
//! Каждый тик юнит делает шаг к первой из них по прямой с постоянной
//! скоростью; дойдя, убирает её из пути и идёт к следующей. Сам путь
//! в обход препятствий считает очередь запросов пути (`path_queue.rs`).
//! Соседа на пути юнит объезжает: куда отвернуть, решает `avoidance.rs`,
//! здесь поворот только применяется. После движения пересекающихся
//! юнитов расталкивает `collision.rs`. Скорости поворота и разгона пока
//! нет: они появятся в шаге 6.5.
//!
//! Два решения, которые важны для детерминизма и для реплеев:
//! - Направление считается заново каждый тик от текущей позиции. Ошибка
//!   округления одного шага не накапливается: следующий шаг снова
//!   нацелен точно в точку пути.
//! - Когда до точки остаётся не больше одного шага, юнит не «доезжает
//!   остаток», а встаёт ровно в неё. Позиция после прибытия совпадает
//!   с целью бит в бит, и юнит не дрожит вокруг точки.

use crate::avoidance::{slot_of, steered_directions};
use crate::fixed::Fixed;
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Сколько единиц мира юнит проезжает за один тик. Пока одна скорость
/// на всех: 1/4 за тик это 7,5 единицы в секунду.
///
/// Это функция, а не константа: `Fixed::from_ratio` нельзя вызвать
/// при объявлении `const`.
pub fn unit_speed_per_tick() -> Fixed {
    Fixed::from_ratio(1, 4)
}

/// Система: двигает по пути каждый юнит, у которого он есть.
/// В `World::step()` идёт после команд и запросов пути.
///
/// `grid` должна быть построена из нынешних позиций юнитов: в `step()`
/// она строится строкой выше, между ними мир не меняется.
pub fn move_units(world: &mut World, grid: &SpatialGrid) {
    let speed = unit_speed_per_tick();

    // Проход 1: только чтение. Кому и куда отвернуть от соседа, решается
    // по позициям начала тика для всех юнитов разом. Если бы юнит решал
    // это прямо перед своим шагом, он видел бы часть соседей уже
    // сдвинутыми, и результат зависел бы от порядка обхода.
    let steered = steered_directions(&world.units, grid);

    // Проход 2: каждый юнит делает свой шаг. `world.map` и `world.units`
    // это разные поля, поэтому карту можно читать, пока юниты меняются.
    let map = &world.map;
    for unit in world.units.iter_mut() {
        // Цель шага это первая точка пути. `first` даёт ссылку на неё
        // или `None`, если список пуст.
        let target = match unit.path.first() {
            Some(target) => *target,
            // Пути нет: юнит стоит.
            None => continue,
        };

        let to_target = target - unit.position;
        let distance = to_target.length();

        // До точки не больше одного шага: встаём точно в неё и убираем
        // её из пути. Со следующего тика юнит идёт к следующей точке,
        // а если точек не осталось, стоит. Остаток шага на повороте
        // не переносится на следующий отрезок: так проще, а теряется
        // меньше одного шага на поворот.
        // Сюда же попадает точка, равная текущей позиции (расстояние 0),
        // поэтому ниже деления на ноль быть не может.
        // Правило прибытия старше избегания: в шаге от точки юнит уже
        // не отворачивает.
        if distance <= speed {
            unit.position = target;
            // `remove(0)` убирает первый элемент и сдвигает остальные.
            // Точек в пути единицы, сдвиг ничего не стоит.
            unit.path.remove(0);
            continue;
        }

        // Прямой шаг это вектор к цели, укороченный до длины `speed`:
        // `to_target * speed / distance`. Сначала умножение, потом
        // деление: так теряется меньше точности. Оба действия округляют
        // к нулю, поэтому шаг не длиннее `speed` и перелететь цель нельзя.
        let straight_step = Vec2Fixed::new(
            to_target.x * speed / distance,
            to_target.y * speed / distance,
        );

        let step = match steered[slot_of(unit)] {
            // Объезжать некого: юнит едет как до появления избегания,
            // бит в бит.
            None => straight_step,
            Some(direction) => {
                let steered_step = direction.scale(speed);
                // Путь проложен в обход стен, а поворот про стены
                // не знает. Если он уводит в стену, юнит в этом тике
                // едет прямо по пути.
                if step_enters_wall(map, unit.position, unit.position + steered_step) {
                    straight_step
                } else {
                    steered_step
                }
            }
        };
        unit.position = unit.position + step;
    }
}

/// Ведёт ли шаг из точки `from` в точку `to` из проходимой клетки
/// в непроходимую. То же правило, что у толчка в `collision.rs`
/// (`push_is_blocked`); это второе применение, общая функция появится
/// на третьем.
fn step_enters_wall(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    let to_cell = match map.cell_at(to) {
        Some(cell) => cell,
        // Вне карты препятствий нет (временное правило из шага 4.9).
        None => return false,
    };
    if map.is_passable(to_cell) {
        return false;
    }
    // Юнит, уже стоящий в стене, из неё выезжает (решение № 39).
    match map.cell_at(from) {
        Some(from_cell) => map.is_passable(from_cell),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::{CellCoord, Map};
    use crate::map_text::parse_map;
    use crate::test_maps::{map_from, random_map};
    use crate::unit::{Unit, UnitId};
    use crate::unit_path::path_for_unit;
    use proptest::prelude::*;

    /// Приказывает юниту идти в точку; приказ сработает в ближайшем шаге.
    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    /// Копия юнита: чтобы сравнивать его состояние до и после шага.
    fn unit(world: &World, id: UnitId) -> Unit {
        // `clone` здесь нужен по смыслу: тест сравнивает снимок юнита
        // до шага с юнитом после шага.
        world.units.get(id).expect("юнит никто не удалял").clone()
    }

    /// Расстояние от юнита до точки.
    fn distance_to(world: &World, id: UnitId, point: Vec2Fixed) -> Fixed {
        (point - unit(world, id).position).length()
    }

    #[test]
    fn unit_without_target_stays() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let before = unit(&world, id);

        for _ in 0..10 {
            world.step();
        }

        assert_eq!(unit(&world, id), before);
    }

    #[test]
    fn unit_moves_along_the_axis_and_stops_at_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::from_ints(10, 0);
        order_move(&mut world, id, target);

        // Первый шаг делается в том же тике, в котором применена команда.
        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );

        // 10 единиц по 1/4 за тик это 40 шагов. После 39 юнит в одном
        // шаге от цели и ещё едет.
        for _ in 1..39 {
            world.step();
        }
        let almost = Vec2Fixed::new(Fixed::from_ratio(39, 4), Fixed::ZERO);
        assert_eq!(unit(&world, id).position, almost);
        assert_eq!(unit(&world, id).destination(), Some(target));

        // Сороковой шаг: юнит точно в цели, цель сброшена.
        world.step();
        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn unit_stays_at_the_target_after_arrival() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(1, 0));
        for _ in 0..4 {
            world.step();
        }
        let arrived = unit(&world, id);
        assert_eq!(arrived.position, Vec2Fixed::from_ints(1, 0));
        assert_eq!(arrived.destination(), None);

        for _ in 0..10 {
            world.step();
            assert_eq!(unit(&world, id), arrived);
        }
    }

    #[test]
    fn unit_moves_diagonally_straight_to_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        // Треугольник 3-4-5: до цели ровно 50 единиц, это 200 шагов.
        let target = Vec2Fixed::from_ints(30, 40);
        order_move(&mut world, id, target);

        let speed = unit_speed_per_tick();
        let mut steps = 0;
        loop {
            let position_before = unit(&world, id).position;
            let distance_before = distance_to(&world, id, target);

            world.step();
            steps += 1;

            // Шаг не длиннее скорости, и каждый шаг приближает к цели.
            let step_length = (unit(&world, id).position - position_before).length();
            assert!(step_length <= speed);
            assert!(distance_to(&world, id, target) < distance_before);
            assert!(steps <= 201, "юнит не доехал за 201 шаг");

            // Цель сброшена: юнит приехал.
            if unit(&world, id).path.is_empty() {
                break;
            }
        }

        // Шаги из-за округления чуть короче скорости, поэтому на дорогу
        // может уйти один лишний тик.
        assert!(steps == 200 || steps == 201, "шагов: {steps}");
        assert_eq!(unit(&world, id).position, target);
    }

    #[test]
    fn movement_is_symmetric_for_opposite_directions() {
        // Округление к нулю не должно делать движение «влево вниз»
        // иным, чем «вправо вверх».
        let mut positive = World::new(0, Map::new(8, 8));
        let positive_id = positive.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut positive, positive_id, Vec2Fixed::from_ints(10, 10));

        let mut negative = World::new(0, Map::new(8, 8));
        let negative_id = negative.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut negative, negative_id, Vec2Fixed::from_ints(-10, -10));

        for _ in 0..100 {
            positive.step();
            negative.step();
            assert_eq!(
                unit(&negative, negative_id).position,
                -unit(&positive, positive_id).position
            );
        }

        assert_eq!(
            unit(&negative, negative_id).position,
            Vec2Fixed::from_ints(-10, -10)
        );
        assert_eq!(unit(&negative, negative_id).destination(), None);
    }

    #[test]
    fn target_closer_than_one_step_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::new(Fixed::from_ratio(1, 10), Fixed::ZERO);
        order_move(&mut world, id, target);

        world.step();

        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn target_equal_to_position_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let start = Vec2Fixed::from_ints(3, 4);
        let id = world.units.spawn(start);
        order_move(&mut world, id, start);

        world.step();

        assert_eq!(unit(&world, id).position, start);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn new_command_on_the_way_turns_the_unit() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        for _ in 0..4 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(1, 0));

        // Новая цель прямо «вверх» от текущей позиции: первый же шаг
        // идёт к ней, по X юнит больше не движется.
        let new_target = Vec2Fixed::from_ints(1, 5);
        order_move(&mut world, id, new_target);
        world.step();
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::ONE, Fixed::from_ratio(1, 4))
        );

        for _ in 1..20 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, new_target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn units_move_independently() {
        let mut world = World::new(0, Map::new(8, 8));
        let right = world.units.spawn(Vec2Fixed::ZERO);
        let down = world.units.spawn(Vec2Fixed::from_ints(0, 5));
        let idle = world.units.spawn(Vec2Fixed::from_ints(7, 7));
        order_move(&mut world, right, Vec2Fixed::from_ints(10, 0));
        order_move(&mut world, down, Vec2Fixed::from_ints(0, -5));

        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, right).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );
        assert_eq!(
            unit(&world, down).position,
            Vec2Fixed::new(Fixed::ZERO, Fixed::from_ratio(19, 4))
        );
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));

        // Обоим до цели 10 единиц: приезжают одновременно.
        for _ in 1..40 {
            world.step();
        }
        assert_eq!(unit(&world, right).position, Vec2Fixed::from_ints(10, 0));
        assert_eq!(unit(&world, down).position, Vec2Fixed::from_ints(0, -5));
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));
    }

    #[test]
    fn marked_unit_with_a_target_does_not_break_the_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        world.units.mark_for_removal(id);

        world.step();

        assert_eq!(world.units.get(id), None);
    }

    // ---------- Движение в обход препятствий ----------

    /// Мир с картой 7 на 3 клетки (14 на 6 метров) и стеной посередине.
    /// Из клетки (2, 0) в клетку (2, 2) путь идёт в обход слева, через
    /// центры клеток (0, 0) и (0, 2): точки (1, 1) и (1, 5).
    fn world_with_a_wall() -> World {
        World::new(0, map_from(&[".......", ".####..", "......."]))
    }

    /// Стоит ли юнит в проходимой клетке карты.
    fn stands_on_passable_ground(world: &World, id: UnitId) -> bool {
        match world.map.cell_at(unit(world, id).position) {
            Some(cell) => world.map.is_passable(cell),
            None => false,
        }
    }

    #[test]
    fn unit_goes_around_a_wall_and_never_enters_it() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        let target = Vec2Fixed::from_ints(5, 5);
        order_move(&mut world, id, target);

        // Три отрезка по 4 метра: 16 шагов каждый, всего 48.
        for step in 1..=48 {
            world.step();
            if step < 48 {
                assert!(
                    !unit(&world, id).path.is_empty(),
                    "приехал рано, шаг {step}"
                );
            }
            assert!(
                stands_on_passable_ground(&world, id),
                "шаг {step}: юнит в стене или вне карты, {:?}",
                unit(&world, id).position
            );
        }

        assert_eq!(unit(&world, id).position, target);
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn unit_stops_exactly_at_each_turning_point() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        let target = Vec2Fixed::from_ints(5, 5);
        order_move(&mut world, id, target);

        let first_turn = Vec2Fixed::from_ints(1, 1);
        let second_turn = Vec2Fixed::from_ints(1, 5);

        // Путь записан в том же тике, в котором применён приказ.
        world.step();
        assert_eq!(unit(&world, id).path, vec![first_turn, second_turn, target]);
        assert_eq!(unit(&world, id).destination(), Some(target));

        // Шестнадцатый шаг: юнит ровно в первой точке поворота, она
        // убрана из пути.
        for _ in 1..16 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, first_turn);
        assert_eq!(unit(&world, id).path, vec![second_turn, target]);

        // Следующий шаг уже идёт ко второй точке: вверх, а не дальше влево.
        world.step();
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::ONE, Fixed::from_ratio(5, 4))
        );

        for _ in 17..32 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, second_turn);
        assert_eq!(unit(&world, id).path, vec![target]);
    }

    #[test]
    fn new_order_on_the_way_replaces_the_whole_path() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));
        for _ in 0..8 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(3, 1));
        assert_eq!(unit(&world, id).path.len(), 3);

        // Новая цель в том же ряду, стена не мешает: в пути одна точка.
        let new_target = Vec2Fixed::from_ints(9, 1);
        order_move(&mut world, id, new_target);
        world.step();
        assert_eq!(unit(&world, id).path, vec![new_target]);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::from_ratio(13, 4), Fixed::ONE)
        );
    }

    #[test]
    fn order_into_a_wall_stops_the_unit() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));
        for _ in 0..8 {
            world.step();
        }
        let position = Vec2Fixed::from_ints(3, 1);
        assert_eq!(unit(&world, id).position, position);

        // Точка (5, 3) лежит в клетке стены. Прежний приказ отменён,
        // новый выполнить нельзя: юнит встаёт там, где был.
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 3));
        for _ in 0..5 {
            world.step();
            assert_eq!(unit(&world, id).position, position);
            assert!(unit(&world, id).path.is_empty());
        }
    }

    #[test]
    fn order_to_an_unreachable_place_leaves_the_unit_standing() {
        // Комната без входа: до клетки (2, 2) не добраться.
        let map = map_from(&[".....", ".###.", ".#.#.", ".###.", "....."]);
        let mut world = World::new(0, map);
        let start = Vec2Fixed::from_ints(1, 1);
        let id = world.units.spawn(start);
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));

        for _ in 0..5 {
            world.step();
            assert_eq!(unit(&world, id).position, start);
            assert!(unit(&world, id).path.is_empty());
        }
    }

    #[test]
    fn unit_on_the_example_map_goes_through_the_gap_in_the_wall() {
        // Тот же юнит и тот же приказ, что у юнита 0 в сценарии
        // `scenarios/on_example_map.txt`: из точки слева от стены в точку
        // справа от неё. Проход в стене это клетка (4, 3).
        let text = include_str!("../../../maps/example.txt");
        let map = parse_map(text).expect("файл карты из репозитория правильный");
        let mut world = World::new(44, map);
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 9));
        let target = Vec2Fixed::from_ints(20, 9);
        order_move(&mut world, id, target);

        let mut went_through_the_gap = false;
        for step in 1..=150 {
            world.step();
            assert!(
                stands_on_passable_ground(&world, id),
                "шаг {step}: юнит в стене или вне карты, {:?}",
                unit(&world, id).position
            );
            if world.map.cell_at(unit(&world, id).position) == Some(CellCoord { x: 4, y: 3 }) {
                went_through_the_gap = true;
            }
        }

        assert!(went_through_the_gap);
        assert_eq!(unit(&world, id).position, target);
        assert!(unit(&world, id).path.is_empty());
    }

    proptest! {
        /// На случайной карте юнит либо приезжает точно в цель за время,
        /// которое следует из длины пути, либо, если пути нет, стоит.
        #[test]
        fn unit_arrives_or_stays_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            start_x in 0u32..12,
            start_y in 0u32..12,
            // Цель в половинах метра: не только центры клеток.
            target_x in 0i32..48,
            target_y in 0i32..48,
        ) {
            let map = random_map(size_x, size_y, &walls);
            // Остаток от деления кладёт клетку и точку внутрь карты.
            let start_cell = CellCoord { x: start_x % size_x, y: start_y % size_y };
            let start = map.cell_center(start_cell);
            let target = Vec2Fixed::new(
                Fixed::from_ratio(target_x % (4 * size_x as i32), 2),
                Fixed::from_ratio(target_y % (4 * size_y as i32), 2),
            );
            let expected_path = path_for_unit(&map, start, target);

            let mut world = World::new(0, map);
            let id = world.units.spawn(start);
            order_move(&mut world, id, target);

            match expected_path {
                Some(path) => {
                    // На каждый отрезок пути: его длина, делённая
                    // на скорость, и два тика запаса, как в тесте ниже.
                    let mut max_steps = 0;
                    let mut leg_start = start;
                    for point in &path {
                        let leg = (*point - leg_start).length();
                        max_steps += (leg / unit_speed_per_tick()).floor_to_int() + 2;
                        leg_start = *point;
                    }
                    for _ in 0..max_steps {
                        world.step();
                    }
                    prop_assert_eq!(unit(&world, id).position, target);
                    prop_assert!(unit(&world, id).path.is_empty());
                }
                None => {
                    for _ in 0..5 {
                        world.step();
                    }
                    prop_assert_eq!(unit(&world, id).position, start);
                    prop_assert!(unit(&world, id).path.is_empty());
                }
            }
        }
    }

    proptest! {
        /// Из любой точки в любую юнит приезжает точно в цель, по пути
        /// не удаляется от неё и не тратит заметно больше времени, чем
        /// расстояние, делённое на скорость.
        #[test]
        fn unit_always_arrives_exactly(
            start_x in -1000i32..1000,
            start_y in -1000i32..1000,
            target_x in -1000i32..1000,
            target_y in -1000i32..1000,
        ) {
            let mut world = World::new(0, Map::new(8, 8));
            let id = world.units.spawn(Vec2Fixed::from_ints(start_x, start_y));
            let target = Vec2Fixed::from_ints(target_x, target_y);
            order_move(&mut world, id, target);

            // Два тика запаса: один на неполный последний шаг, один
            // на шаги, укороченные округлением.
            let distance = distance_to(&world, id, target);
            let max_steps = (distance / unit_speed_per_tick()).floor_to_int() + 2;

            let mut previous_distance = distance;
            for _ in 0..max_steps {
                world.step();
                let current_distance = distance_to(&world, id, target);
                prop_assert!(current_distance <= previous_distance);
                previous_distance = current_distance;
            }

            prop_assert_eq!(unit(&world, id).position, target);
            prop_assert_eq!(unit(&world, id).destination(), None);
        }
    }
}
