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
//! Упрощение. Прямая видимость проверена между центрами клеток, а юнит
//! идёт от своей позиции и до точки приказа. Первый и последний отрезки
//! сдвинуты относительно проверенных не больше чем на половину клетки
//! и могут задеть угол стены. Юнит от этого не застревает: поиск пути
//! разрешает старт из непроходимой клетки. Точная проверка появится
//! вместе с радиусом юнита.
//!
//! Вне карты сетки нет. Если позиция юнита или цель лежит вне карты,
//! путь это одна точка, цель: юнит идёт по прямой, как до появления
//! поиска пути. Правило временное: запрет юнитов и целей вне карты
//! это отдельный шаг.

use crate::map::{CellCoord, Map};
use crate::path_smoothing::smooth_path;
use crate::pathfinding::find_path;
use crate::vec2::Vec2Fixed;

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
    Some(points_from_cells(map, &cells, target))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::test_maps::map_from;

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
}
