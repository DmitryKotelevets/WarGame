//! Путь для юнита: от точки мира до точки мира в обход препятствий.
//!
//! `path_for_unit` соединяет два этапа. `find_path` находит маршрут
//! по клеткам, `smooth_path` оставляет от него точки поворота. Здесь
//! клетки превращаются обратно в точки мира, по которым юнит пойдёт
//! по прямым. Функция чистая.
//!
//! В игре путь считает очередь запросов (`path_queue.rs`): она ведёт
//! поиск кусками по тикам и превращает найденные клетки в точки той же
//! функцией `points_from_cells`. `path_for_unit` это путь целиком
//! за один вызов: им пользуются тесты, и он же служит образцом того,
//! что очередь должна выдать в итоге.
//!
//! Какие точки попадают в путь:
//! - первая точка поворота (клетка, где юнит стоит) пропускается: юнит
//!   уже в ней;
//! - у промежуточных точек поворота берутся центры клеток;
//! - последней стоит сама точка приказа, а не центр её клетки: юнит
//!   должен приехать туда, куда кликнул игрок.
//!
//! На открытом месте путь поэтому состоит из одной точки, цели приказа.
//!
//! Прямая видимость при сглаживании проверена между центрами клеток,
//! а юнит идёт от своей позиции и до точки приказа. Первый и последний
//! отрезки поэтому могли бы задеть угол стены. Это исправляет
//! `connect_ends`: где прямая закрыта, юнит едет через центр клетки.
//! «Закрыта» значит, что по ней не проедет корпус радиуса `UNIT_RADIUS`.
//!
//! Вне карты сетки нет. Если позиция юнита или цель лежит вне карты,
//! путь это одна точка, цель: юнит идёт по прямой, как до появления
//! поиска пути. Правило временное: запрет юнитов и целей вне карты
//! это отдельный шаг.

use crate::map::{CellCoord, Map};
use crate::path_smoothing::smooth_path;
use crate::pathfinding::find_path;
use crate::unit::UNIT_RADIUS;
use crate::vec2::Vec2Fixed;
use crate::wide_way::is_wide_way_clear;

/// Путь от точки `from` до точки `target`: точки, которые нужно пройти
/// по порядку; последняя это `target`. Список не бывает пустым.
///
/// `None`: пути нет. Цель лежит в непроходимой клетке или до неё
/// не добраться.
pub fn path_for_unit(map: &Map, from: Vec2Fixed, target: Vec2Fixed) -> Option<Vec<Vec2Fixed>> {
    // Вне карты сетки нет: по прямой (см. начало файла).
    let start_cell = match map.cell_at(from) {
        Some(cell) => cell,
        None => return Some(vec![target]),
    };
    let goal_cell = match map.cell_at(target) {
        Some(cell) => cell,
        None => return Some(vec![target]),
    };

    // `?` в конце: если пути нет (`None`), функция сразу возвращает
    // `None`; иначе в `cells` попадает сам путь.
    let cells = find_path(map, start_cell, goal_cell)?;
    let path = points_from_cells(map, &cells, target);
    Some(connect_ends(map, from, path))
}

/// Точки пути юнита по найденному пути из клеток: путь сглаживается,
/// у промежуточных точек поворота берутся центры клеток, в конце
/// ставится сама точка приказа `target`. Список не бывает пустым.
///
/// `cells` это результат поиска пути: клетки от клетки юнита до клетки
/// цели. Отдельная функция, потому что поиск бывает двух видов: сразу
/// (`path_for_unit`) и кусками по тикам (`path_queue.rs`).
pub fn points_from_cells(map: &Map, cells: &[CellCoord], target: Vec2Fixed) -> Vec<Vec2Fixed> {
    let turning_points = smooth_path(map, cells);

    // Первая точка поворота это клетка юнита, последняя это клетка цели.
    // Между ними берём центры клеток, в конце ставим саму цель.
    let last = turning_points.len() - 1;
    let mut path = Vec::new();
    for (index, cell) in turning_points.iter().enumerate() {
        if index == 0 || index == last {
            continue;
        }
        path.push(map.cell_center(*cell));
    }
    path.push(target);
    path
}

/// Стыкует концы найденного пути с настоящими точками: юнит стоит
/// в `from`, а не в центре своей клетки, и последняя точка пути тоже
/// не центр. Если по прямой из `from` до первой точки корпус не проедет,
/// перед ней встаёт центр клетки юнита; если не проедет по последнему
/// отрезку, перед последней точкой встаёт центр её клетки. До центра
/// своей клетки корпус доезжает всегда, а между центрами прямую уже
/// проверило сглаживание, поэтому весь путь чист.
///
/// Без этого юнит, не видящий первую точку, запрашивал бы путь заново
/// (`lost_point.rs`) и каждый раз получал бы тот же самый.
///
/// Путь не меняется, если юнит стоит в стене (из неё он выезжает
/// по прямой) или одна из крайних точек лежит вне карты (клеток там нет).
pub fn connect_ends(map: &Map, from: Vec2Fixed, mut path: Vec<Vec2Fixed>) -> Vec<Vec2Fixed> {
    let last = match path.last() {
        Some(last) => *last,
        None => panic!("connect_ends: path is empty"),
    };
    // `let ... else`: если значения нет, выполняется ветка `else`,
    // и она обязана выйти из функции.
    let Some(from_cell) = map.cell_at(from) else {
        return path;
    };
    let Some(last_cell) = map.cell_at(last) else {
        return path;
    };
    if !map.is_passable(from_cell) {
        return path;
    }

    if !is_wide_way_clear(map, from, path[0], UNIT_RADIUS) {
        path.insert(0, map.cell_center(from_cell));
    }
    // Если точка в пути одна, последний отрезок это он же первый,
    // и он уже проверен.
    if path.len() >= 2 {
        let last_index = path.len() - 1;
        if !is_wide_way_clear(map, path[last_index - 1], last, UNIT_RADIUS) {
            path.insert(last_index, map.cell_center(last_cell));
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::straight_way::is_straight_way_clear;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Точка мира из двух целых.
    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Стена из четырёх клеток посреди карты 7 на 3; клетка это 2 метра.
    /// Обойти её ближе слева.
    fn map_with_a_wall() -> Map {
        map_from(&[".......", ".####..", "......."])
    }

    /// Комната без входа посреди карты 5 на 5.
    fn closed_room() -> Map {
        map_from(&[".....", ".###.", ".#.#.", ".###.", "....."])
    }

    #[test]
    fn path_in_the_open_is_the_target_alone() {
        let map = Map::new(8, 8);
        // Цель не в центре клетки: в путь попадает она сама.
        let target = Vec2Fixed::new(Fixed::from_ratio(27, 2), Fixed::from_ratio(31, 4));
        assert_eq!(path_for_unit(&map, point(1, 1), target), Some(vec![target]));
    }

    #[test]
    fn path_inside_one_cell_is_the_target_alone() {
        let map = Map::new(8, 8);
        // Обе точки в клетке (1, 1): x и y от 2 до 4.
        let from = Vec2Fixed::new(Fixed::from_ratio(5, 2), Fixed::from_ratio(5, 2));
        let target = Vec2Fixed::new(Fixed::from_ratio(7, 2), Fixed::from_int(3));
        assert_eq!(path_for_unit(&map, from, target), Some(vec![target]));
    }

    #[test]
    fn path_around_a_wall_goes_through_the_centres_of_turning_points() {
        let map = map_with_a_wall();
        // Из клетки (2, 0) в клетку (2, 2), стена между ними. Точки
        // поворота те же, что в тесте сглаживания: клетки (2, 0), (0, 0),
        // (0, 2), (2, 2). Первая пропускается, у второй и третьей
        // берутся центры (1, 1) и (1, 5), вместо центра последней стоит
        // сама цель.
        let from = point(5, 1);
        let target = Vec2Fixed::new(Fixed::from_ratio(11, 2), Fixed::from_ratio(21, 4));
        assert_eq!(map.cell_at(from), Some(cell(2, 0)));
        assert_eq!(map.cell_at(target), Some(cell(2, 2)));
        assert_eq!(
            path_for_unit(&map, from, target),
            Some(vec![point(1, 1), point(1, 5), target])
        );
    }

    #[test]
    fn target_in_a_wall_has_no_path() {
        let map = map_with_a_wall();
        // Точка (5, 3) лежит в клетке стены (2, 1).
        assert_eq!(path_for_unit(&map, point(5, 1), point(5, 3)), None);
    }

    #[test]
    fn target_that_cannot_be_reached_has_no_path() {
        let map = closed_room();
        // Точка (5, 5) это середина комнаты, клетка (2, 2).
        assert_eq!(path_for_unit(&map, point(1, 1), point(5, 5)), None);
    }

    #[test]
    fn unit_standing_in_a_wall_gets_a_path_out() {
        let map = map_with_a_wall();
        // Юнит в клетке стены (1, 1), цель рядом, в клетке (0, 1).
        assert_eq!(
            path_for_unit(&map, point(3, 3), point(1, 3)),
            Some(vec![point(1, 3)])
        );
    }

    #[test]
    fn outside_the_map_the_path_is_a_straight_line() {
        let map = map_with_a_wall();
        // Цель вне карты, даже за стеной.
        assert_eq!(
            path_for_unit(&map, point(5, 1), point(5, 100)),
            Some(vec![point(5, 100)])
        );
        // Юнит вне карты.
        assert_eq!(
            path_for_unit(&map, point(-3, 1), point(5, 5)),
            Some(vec![point(5, 5)])
        );
        // Оба вне карты.
        assert_eq!(
            path_for_unit(&map, point(-3, -3), point(100, 100)),
            Some(vec![point(100, 100)])
        );
    }

    #[test]
    fn same_request_gives_the_same_path() {
        let map = map_with_a_wall();
        let first = path_for_unit(&map, point(5, 1), point(5, 5));
        let second = path_for_unit(&map, point(5, 1), point(5, 5));
        assert!(first.is_some());
        assert_eq!(first, second);
    }

    // ---------- Стыковка концов пути ----------

    /// Карта 3 на 3 клетки со стеной в клетке (0, 1). Центры клеток (0, 0)
    /// и (2, 1), точки (1, 1) и (5, 3), видят друг друга, а из точки
    /// `behind_the_corner` в той же клетке (0, 0) прямую к (5, 3)
    /// закрывает стена.
    fn map_with_a_corner() -> Map {
        map_from(&["...", "#..", "..."])
    }

    fn behind_the_corner() -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(1, 2), Fixed::from_ratio(7, 4))
    }

    #[test]
    fn clear_path_is_not_changed() {
        let map = map_with_a_corner();
        let path = vec![point(5, 1), point(5, 5)];
        assert_eq!(connect_ends(&map, point(1, 1), path.clone()), path);
    }

    #[test]
    fn hidden_first_point_is_reached_through_the_centre_of_the_units_cell() {
        let map = map_with_a_corner();
        assert_eq!(
            connect_ends(&map, behind_the_corner(), vec![point(5, 3), point(5, 5)]),
            vec![point(1, 1), point(5, 3), point(5, 5)]
        );
    }

    #[test]
    fn hidden_last_point_is_reached_through_the_centre_of_its_cell() {
        let map = map_with_a_corner();
        let target = behind_the_corner();
        assert_eq!(
            connect_ends(&map, point(5, 5), vec![point(5, 3), target]),
            vec![point(5, 3), point(1, 1), target]
        );
    }

    #[test]
    fn single_hidden_point_gets_both_centres() {
        let map = map_with_a_corner();
        let from = Vec2Fixed::new(Fixed::from_ratio(21, 4), Fixed::from_ratio(15, 4));
        let target = behind_the_corner();
        assert_eq!(
            connect_ends(&map, from, vec![target]),
            vec![point(5, 3), point(1, 1), target]
        );
    }

    #[test]
    fn path_from_a_wall_or_outside_the_map_is_not_changed() {
        let map = map_with_a_corner();
        // Юнит в стене, юнит вне карты, цель вне карты.
        for (from, target) in [
            (point(1, 3), point(5, 3)),
            (point(-3, 1), point(5, 3)),
            (point(1, 1), point(-3, 5)),
        ] {
            assert_eq!(connect_ends(&map, from, vec![target]), vec![target]);
        }
    }

    proptest! {
        /// Готовый путь между любыми двумя точками чист на каждом отрезке:
        /// юнит, которого никто не толкает, ни разу не заденет стену.
        #[test]
        fn every_leg_of_the_path_is_clear_on_random_maps(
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
            let target = on_map(target_x, target_y);
            let from_cell = map.cell_at(from).expect("точка на карте");
            prop_assume!(map.is_passable(from_cell));

            if let Some(path) = path_for_unit(&map, from, target) {
                prop_assert_eq!(path.last(), Some(&target));
                let mut leg_start = from;
                for point in path {
                    prop_assert!(
                        is_straight_way_clear(&map, leg_start, point),
                        "отрезок {:?} - {:?} задевает стену", leg_start, point
                    );
                    leg_start = point;
                }
            }
        }
    }
}
