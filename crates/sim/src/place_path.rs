//! Путь юнита до своего места в строю: где свернуть с общего пути.
//!
//! Групповой поиск (`group_search.rs`) ведёт всех юнитов группы в одну
//! клетку, клетку точки приказа. А встать каждый должен на своё место
//! в строю (`formation.rs`). Этот модуль решает, в какой клетке общего
//! пути юнит сворачивает на своё место, и отдаёт готовые точки пути.
//!
//! Правило:
//! 1. Зона строя это квадрат клеток вокруг клетки цели, в который
//!    попадают все места группы, и ещё одна клетка запаса
//!    (`zone_radius`).
//! 2. Юнит едет по общему пути. В первой клетке пути внутри зоны,
//!    откуда корпус проходит до места по прямой, он сворачивает на место.
//! 3. Общий путь до клетки поворота сглаживается, как любой другой
//!    (`smooth_path`). Если место видно уже из предыдущей точки
//!    поворота, клетка поворота не нужна и выбрасывается. Поэтому
//!    на открытом месте путь это одна точка, само место.
//!
//! Зачем зона. Без неё видимость места пришлось бы проверять из каждой
//! клетки пути, начиная с первой, а одна проверка это проход по прямой
//! через всю карту. С зоной работа зависит от размера строя, а не карты.
//!
//! Правило измерено черновиком шага 6.8.1: своё место увидели все юниты,
//! пути вышли длиннее личных не больше чем на 6%.
//!
//! «Видно» здесь значит «проедет корпус» (`is_way_clear_for_body`).
//! Проверено это между центрами клеток, а юнит едет от своей
//! позиции и в саму точку места. Крайние отрезки исправляет
//! `connect_ends` из `unit_path.rs`, её вызывает `group_request.rs`.
//!
//! Обе функции чистые: мир они не видят. Вызывает их очередь путей,
//! когда раздаёт юнитам результат группового поиска.

use crate::map::{CellCoord, Map};
use crate::path_smoothing::{is_way_clear_for_body, smooth_path};
use crate::vec2::Vec2Fixed;

/// Радиус зоны строя в клетках: зона это клетки, до которых от клетки
/// цели не больше `zone_radius` шагов. Считается один раз на группу.
///
/// `places` это места группы в строю. Место вне карты пропускается:
/// клетки у него нет. Клетка цели вне карты это паника.
pub fn zone_radius(map: &Map, target_cell: CellCoord, places: &[Vec2Fixed]) -> u32 {
    if !map.contains(target_cell) {
        panic!(
            "zone_radius: target cell ({}, {}) is outside the map of size {} x {}",
            target_cell.x,
            target_cell.y,
            map.size_x(),
            map.size_y()
        );
    }

    // Расстояние до самого дальнего места.
    let mut farthest = 0;
    for place in places {
        if let Some(place_cell) = map.cell_at(*place) {
            farthest = farthest.max(cell_distance(place_cell, target_cell));
        }
    }
    // Клетка запаса: юнит сворачивает, не доезжая до крайних мест строя,
    // а не уже среди них.
    farthest + 1
}

/// Точки пути юнита до его места в строю `place`: точки, которые нужно
/// пройти по порядку; последняя это само место. Список не бывает пустым.
///
/// `cells` это общий путь группы для этого юнита, ответ
/// `GroupSearch::path_from`: клетки от клетки юнита до клетки цели.
/// Пустой список это паника: `path_from` такого не возвращает.
///
/// `None`: место не видно ни из одной клетки пути внутри зоны строя
/// или само лежит в непроходимой клетке. Такому юниту нужен личный
/// поиск пути.
///
/// Место вне карты: сетки там нет, и видимость проверять нечем. Юнит
/// едет по общему пути до центра клетки цели и оттуда на место.
/// Правило временное, как в `unit_path.rs`.
pub fn points_to_place(
    map: &Map,
    cells: &[CellCoord],
    zone_radius: u32,
    place: Vec2Fixed,
) -> Option<Vec<Vec2Fixed>> {
    if cells.is_empty() {
        panic!("points_to_place: cells are empty");
    }
    let target_cell = cells[cells.len() - 1];

    let place_cell = match map.cell_at(place) {
        Some(cell) => cell,
        None => {
            // Место вне карты: общий путь целиком, потом место.
            let turning_points = smooth_path(map, cells);
            return Some(points_through(map, &turning_points, place));
        }
    };

    // Номер клетки, где юнит сворачивает с общего пути: первая клетка
    // внутри зоны строя, откуда место видно. Клетки по дороге к зоне
    // пропускаются без проверки (зачем, сказано в начале файла).
    let mut turn_off = None;
    for (index, cell) in cells.iter().enumerate() {
        if cell_distance(*cell, target_cell) > zone_radius {
            continue;
        }
        if is_way_clear_for_body(map, *cell, place_cell) {
            turn_off = Some(index);
            break;
        }
    }
    // `?`: если такой клетки нет (`None`), функция сразу возвращает `None`.
    let turn_off = turn_off?;

    // Общий путь от клетки юнита до клетки поворота включительно.
    let mut turning_points = smooth_path(map, &cells[..=turn_off]);

    // Клетка поворота стоит в списке последней. Если место видно уже
    // из предыдущей точки поворота, заезжать в неё незачем.
    if turning_points.len() >= 2 {
        let before_last = turning_points[turning_points.len() - 2];
        if is_way_clear_for_body(map, before_last, place_cell) {
            turning_points.pop();
        }
    }

    Some(points_through(map, &turning_points, place))
}

/// Точки пути по точкам поворота: центры клеток, в конце само место.
/// Первая точка поворота это клетка юнита, она пропускается: юнит уже
/// в ней.
fn points_through(map: &Map, turning_points: &[CellCoord], place: Vec2Fixed) -> Vec<Vec2Fixed> {
    let mut path = Vec::new();
    for cell in &turning_points[1..] {
        path.push(map.cell_center(*cell));
    }
    path.push(place);
    path
}

/// Расстояние между клетками в шагах, если шаг по диагонали считать
/// за один: большее из расстояний по двум осям.
fn cell_distance(first: CellCoord, second: CellCoord) -> u32 {
    let dx = first.x.abs_diff(second.x);
    let dy = first.y.abs_diff(second.y);
    dx.max(dy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::path_smoothing::is_way_clear_for_body;
    use crate::pathfinding::find_path;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Точка мира из двух целых.
    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Точка внутри клетки, но не в её центре: на 1/2 правее и на 1/4
    /// выше. Клетка это 2 метра, так что точка остаётся в той же клетке.
    fn off_centre(map: &Map, cell: CellCoord) -> Vec2Fixed {
        map.cell_center(cell) + Vec2Fixed::new(Fixed::from_ratio(1, 2), Fixed::from_ratio(1, 4))
    }

    /// Путь по строке `y` слева направо: клетки от `from_x` до `to_x`.
    fn row_path(y: u32, from_x: u32, to_x: u32) -> Vec<CellCoord> {
        (from_x..=to_x).map(|x| cell(x, y)).collect()
    }

    /// Стена сверху вниз, под ней проход в две клетки; клетка это 2 метра.
    fn map_with_a_wall() -> Map {
        map_from(&[
            "....#.......",
            "....#.......",
            "....#.......",
            "....#.......",
            "............",
            "............",
        ])
    }

    /// Общий путь на карте `map_with_a_wall`: из клетки (1, 4) вниз,
    /// под стену и по строке 1 до клетки цели (9, 1). Если сгладить его
    /// целиком, точек поворота три: (1, 4), (3, 1) и (9, 1). Из клетки
    /// (1, 4) клетка (4, 1) уже не видна: прямая задевает угол стены.
    fn path_under_the_wall() -> Vec<CellCoord> {
        let mut cells = vec![cell(1, 4), cell(1, 3), cell(1, 2), cell(2, 1)];
        cells.extend(row_path(1, 3, 9));
        cells
    }

    /// Карта, где справа от цели стена на четыре строки.
    fn map_with_a_wall_on_the_right() -> Map {
        map_from(&["........", ".....#..", ".....#..", ".....#..", ".....#.."])
    }

    #[test]
    fn path_in_the_open_is_the_place_alone() {
        let map = Map::new(12, 6);
        // Юнит едет по нижней строке к цели в клетке (10, 0), его место
        // в стороне, в клетке (9, 3). Место видно с самого начала.
        let cells = row_path(0, 0, 10);
        let place = off_centre(&map, cell(9, 3));
        assert_eq!(points_to_place(&map, &cells, 4, place), Some(vec![place]));
    }

    #[test]
    fn unit_in_the_target_cell_goes_straight_to_its_place() {
        let map = Map::new(8, 8);
        let place = off_centre(&map, cell(4, 4));
        assert_eq!(
            points_to_place(&map, &[cell(3, 3)], 2, place),
            Some(vec![place])
        );
    }

    #[test]
    fn place_seen_from_the_last_corner_needs_no_turn_off_point() {
        let map = map_with_a_wall();
        let cells = path_under_the_wall();
        // Место в клетке (10, 0), зона это клетки не дальше 3 от цели
        // (9, 1). Первая клетка пути в зоне это (6, 1), место из неё
        // видно. Но оно видно и от угла стены, из клетки (3, 1): клетка
        // (6, 1) в путь не попадает. Центр клетки (3, 1) это точка (7, 3).
        let place = off_centre(&map, cell(10, 0));
        assert_eq!(
            points_to_place(&map, &cells, 3, place),
            Some(vec![point(7, 3), place])
        );
    }

    #[test]
    fn place_hidden_from_the_last_corner_adds_a_turn_off_point() {
        let map = map_with_a_wall();
        let cells = path_under_the_wall();
        // Место в клетке (5, 4), сразу за стеной. От угла, из клетки
        // (3, 1), его закрывает стена. Зона радиуса 5 начинается
        // с клетки (4, 1): из неё место тоже не видно. Из следующей,
        // (5, 1), видно: прямо вверх. Её центр это точка (11, 3).
        let place = off_centre(&map, cell(5, 4));
        assert_eq!(
            points_to_place(&map, &cells, 5, place),
            Some(vec![point(7, 3), point(11, 3), place])
        );
    }

    #[test]
    fn unit_turns_off_inside_the_zone_even_if_the_place_is_seen_earlier() {
        let map = map_with_a_wall();
        let cells = path_under_the_wall();
        // То же место, что в прошлом тесте, но зона радиуса 2: она
        // начинается с клетки (7, 1). Клетки (5, 1) и (6, 1) место
        // видят, но они вне зоны, и поворот там не ищется. Центр
        // клетки (7, 1) это точка (15, 3).
        let place = off_centre(&map, cell(5, 4));
        assert!(is_way_clear_for_body(&map, cell(5, 1), cell(5, 4)));
        assert_eq!(
            points_to_place(&map, &cells, 2, place),
            Some(vec![point(7, 3), point(15, 3), place])
        );
    }

    #[test]
    fn place_that_is_not_seen_from_the_zone_has_no_path() {
        let map = map_with_a_wall_on_the_right();
        // Путь по строке 1 до цели в клетке (3, 1). Место в клетке
        // (6, 1), за стеной: в обход идти через верхнюю строку,
        // а общий путь туда не заходит.
        let cells = row_path(1, 0, 3);
        let place = off_centre(&map, cell(6, 1));
        assert_eq!(points_to_place(&map, &cells, 4, place), None);
    }

    #[test]
    fn place_in_a_wall_has_no_path() {
        let map = map_with_a_wall_on_the_right();
        let cells = row_path(1, 0, 3);
        let place = off_centre(&map, cell(5, 2));
        assert!(!map.is_passable(cell(5, 2)));
        assert_eq!(points_to_place(&map, &cells, 4, place), None);
    }

    #[test]
    fn place_outside_the_map_is_reached_through_the_target_cell() {
        let map = map_with_a_wall();
        let cells = path_under_the_wall();
        // Карта кончается на x = 24. Общий путь целиком: центр клетки
        // у угла стены (7, 3), центр клетки цели (19, 3), потом место.
        let place = point(25, 3);
        assert_eq!(map.cell_at(place), None);
        assert_eq!(
            points_to_place(&map, &cells, 3, place),
            Some(vec![point(7, 3), point(19, 3), place])
        );
    }

    #[test]
    fn place_at_the_order_point_is_reached_as_by_a_plain_order() {
        let map = Map::new(8, 5);
        // Группа из одного юнита: место это сама точка приказа.
        let cells = row_path(2, 0, 6);
        let target = off_centre(&map, cell(6, 2));
        assert_eq!(points_to_place(&map, &cells, 1, target), Some(vec![target]));
    }

    #[test]
    #[should_panic(expected = "points_to_place: cells are empty")]
    fn empty_path_is_a_panic() {
        let map = Map::new(4, 4);
        points_to_place(&map, &[], 1, point(1, 1));
    }

    #[test]
    fn zone_reaches_the_farthest_place_and_one_cell_more() {
        let map = Map::new(12, 12);
        // Клетки мест: (5, 5), (8, 5) и (5, 1). От клетки цели (5, 5)
        // до них 0, 3 и 4 шага.
        let places = [point(11, 11), point(16, 11), point(11, 3)];
        assert_eq!(zone_radius(&map, cell(5, 5), &places), 5);
    }

    #[test]
    fn zone_distance_counts_a_diagonal_step_as_one() {
        let map = Map::new(12, 12);
        // Клетка места (8, 7): три шага по x, два по y, всего три шага.
        assert_eq!(zone_radius(&map, cell(5, 5), &[point(17, 15)]), 4);
    }

    #[test]
    fn zone_of_one_place_in_the_target_cell_has_radius_one() {
        let map = Map::new(12, 12);
        assert_eq!(zone_radius(&map, cell(5, 5), &[point(11, 11)]), 1);
    }

    #[test]
    fn zone_skips_places_outside_the_map() {
        let map = Map::new(12, 12);
        // Первое место левее карты, клетка второго (6, 5).
        let places = [point(-5, 11), point(13, 11)];
        assert_eq!(zone_radius(&map, cell(5, 5), &places), 2);
    }

    #[test]
    fn zone_of_no_places_has_radius_one() {
        let map = Map::new(12, 12);
        assert_eq!(zone_radius(&map, cell(5, 5), &[]), 1);
    }

    #[test]
    #[should_panic(expected = "zone_radius: target cell (12, 0) is outside the map")]
    fn zone_around_a_cell_outside_the_map_is_a_panic() {
        let map = Map::new(12, 12);
        zone_radius(&map, cell(12, 0), &[]);
    }

    /// Клетка под точкой пути. Точки пути лежат на карте: это центры
    /// клеток и место, которое в этих тестах тоже на карте.
    fn cell_under(map: &Map, point: Vec2Fixed) -> CellCoord {
        map.cell_at(point).expect("точка пути лежит на карте")
    }

    proptest! {
        /// На случайной карте путь до места либо есть и по нему можно
        /// проехать, либо его нет, и тогда место в самом деле не видно
        /// ни из одной клетки общего пути внутри зоны.
        #[test]
        fn path_to_a_place_is_passable_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            (unit_x, unit_y) in (0u32..12, 0u32..12),
            (target_x, target_y) in (0u32..12, 0u32..12),
            (place_x, place_y) in (0u32..12, 0u32..12),
            radius in 1u32..=6,
        ) {
            let map = random_map(size_x, size_y, &walls);
            // Остаток от деления кладёт клетку внутрь карты любого размера.
            let unit = cell(unit_x % size_x, unit_y % size_y);
            let target = cell(target_x % size_x, target_y % size_y);
            let place_cell = cell(place_x % size_x, place_y % size_y);
            let place = off_centre(&map, place_cell);

            // Групповой поиск не отдаёт путь юниту в стене, а личный
            // отдаёт: такие случаи сюда не попадают.
            prop_assume!(map.is_passable(unit));
            let cells = match find_path(&map, unit, target) {
                Some(cells) => cells,
                None => return Ok(()),
            };

            let points = points_to_place(&map, &cells, radius, place);
            // Тот же запрос ещё раз даёт тот же ответ.
            prop_assert_eq!(&points, &points_to_place(&map, &cells, radius, place));

            match points {
                Some(points) => {
                    prop_assert_eq!(points.last(), Some(&place));

                    // Каждая точка, кроме места, это центр клетки общего
                    // пути, и идут они в порядке пути.
                    let mut position = 0;
                    for point in &points[..points.len() - 1] {
                        let found = cells[position..]
                            .iter()
                            .position(|c| map.cell_center(*c) == *point);
                        match found {
                            Some(offset) => position += offset + 1,
                            None => prop_assert!(false, "точка {:?} не с общего пути", point),
                        }
                    }

                    // Каждый отрезок, от клетки юнита до клетки места,
                    // проходит по прямой.
                    let mut previous = unit;
                    for point in &points {
                        let next = cell_under(&map, *point);
                        prop_assert!(
                            is_way_clear_for_body(&map, previous, next),
                            "из {:?} не видно {:?}",
                            previous,
                            next
                        );
                        previous = next;
                    }
                }
                None => {
                    for cell in &cells {
                        let in_the_zone = cell.x.abs_diff(target.x) <= radius
                            && cell.y.abs_diff(target.y) <= radius;
                        if in_the_zone {
                            prop_assert!(
                                !is_way_clear_for_body(&map, *cell, place_cell),
                                "из {:?} место видно, а пути нет",
                                cell
                            );
                        }
                    }
                }
            }
        }
    }
}
