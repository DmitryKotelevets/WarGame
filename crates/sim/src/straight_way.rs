//! Прямая дорога: можно ли пройти по прямой между двумя точками мира.
//!
//! `has_line_of_sight` в `path_smoothing.rs` отвечает на похожий вопрос,
//! но для центров клеток. Едущий юнит в центре клетки почти никогда
//! не стоит, а сдвиг до половины клетки решает, заденет ли отрезок угол
//! стены. Поэтому движению (`movement.rs`) нужна проверка от настоящей
//! позиции юнита.
//!
//! Способ тот же: идём по клеткам, через которые проходит отрезок,
//! и смотрим, что каждая проходима. Отрезок ровно через угол четырёх
//! клеток требует, чтобы проходимы были и обе клетки сбоку.
//!
//! Какую границу клетки отрезок пересечёт раньше, решает сравнение двух
//! долей его длины: `до_вертикальной / длина_по_x`
//! и `до_горизонтальной / длина_по_y`. Вместо деления сравниваются
//! произведения крест-накрест, поэтому ответ точный, без округления.
//! Произведение двух расстояний в долях `Fixed` не помещается в `i64`,
//! отсюда `i128`.
//!
//! Точка на границе двух клеток принадлежит той, которую называет
//! `Map::cell_at`. Это то же правило, по которому движение решает, вошёл
//! ли юнит в стену: юнит, стоящий вплотную к стене, может ехать вдоль неё.

use crate::fixed::Fixed;
use crate::map::{CELL_SIZE, CellCoord, Map};
use crate::vec2::Vec2Fixed;
use std::cmp::Ordering;

/// Можно ли пройти по прямой из точки `from` в точку `to`, не задев
/// непроходимых клеток. Радиус юнита не учитывается: юнит это точка.
///
/// `false`, если хотя бы одна из точек вне карты: клеток там нет,
/// проверить нечего. `false` и для старта в стене.
pub fn is_straight_way_clear(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    let from_cell = match map.cell_at(from) {
        Some(cell) => cell,
        None => return false,
    };
    let to_cell = match map.cell_at(to) {
        Some(cell) => cell,
        None => return false,
    };
    map.is_passable(from_cell)
        && map.is_passable(to_cell)
        && is_clear_between_ends(map, from, to, Map::is_passable)
}

/// То же, но клетки, где лежат сами концы отрезка, могут быть закрыты:
/// проверяются только клетки между ними.
///
/// Какая клетка открыта, решает `is_open`: для дороги это
/// `Map::is_passable`, для выстрела (`line_of_fire.rs`, `shell.rs`)
/// `Map::is_open_to_fire`. Обход клеток у них один.
///
/// `false`, если один из концов вне карты.
pub fn is_clear_between_ends(
    map: &Map,
    from: Vec2Fixed,
    to: Vec2Fixed,
    is_open: fn(&Map, CellCoord) -> bool,
) -> bool {
    let (from_cell, to_cell) = match (map.cell_at(from), map.cell_at(to)) {
        (Some(from_cell), Some(to_cell)) => (from_cell, to_cell),
        (None, _) | (_, None) => return false,
    };

    let along_x = axis_walk(from.x, to.x, from_cell.x, to_cell.x);
    let along_y = axis_walk(from.y, to.y, from_cell.y, to_cell.y);

    // Сколько границ отрезок уже пересёк: вертикальных (шаги по x)
    // и горизонтальных (шаги по y).
    let mut steps_x: u32 = 0;
    let mut steps_y: u32 = 0;
    while steps_x < along_x.borders || steps_y < along_y.borders {
        // `Less`: ближе вертикальная граница, `Greater`: горизонтальная,
        // `Equal`: обе сразу, отрезок идёт через угол. Если по одной
        // из осей все границы пройдены, остаётся другая.
        let nearest = if steps_x == along_x.borders {
            Ordering::Greater
        } else if steps_y == along_y.borders {
            Ordering::Less
        } else {
            // Сравнение долей крест-накрест (см. начало файла).
            let to_vertical = along_x.distance_to_border(steps_x) * along_y.length;
            let to_horizontal = along_y.distance_to_border(steps_y) * along_x.length;
            to_vertical.cmp(&to_horizontal)
        };

        match nearest {
            Ordering::Less => steps_x += 1,
            Ordering::Greater => steps_y += 1,
            Ordering::Equal => {
                // Двух клеток по сторонам от угла отрезок касается:
                // они тоже обязаны быть открыты.
                let beside_x = CellCoord {
                    x: along_x.cell_after(steps_x + 1),
                    y: along_y.cell_after(steps_y),
                };
                let beside_y = CellCoord {
                    x: along_x.cell_after(steps_x),
                    y: along_y.cell_after(steps_y + 1),
                };
                if !is_open(map, beside_x) || !is_open(map, beside_y) {
                    return false;
                }
                steps_x += 1;
                steps_y += 1;
            }
        }

        let cell = CellCoord {
            x: along_x.cell_after(steps_x),
            y: along_y.cell_after(steps_y),
        };
        if cell != to_cell && !is_open(map, cell) {
            return false;
        }
    }
    true
}

/// Движение отрезка вдоль одной оси. Для x и для y расчёт одинаковый,
/// поэтому он записан один раз. Расстояния в долях `Fixed`.
struct AxisWalk {
    /// Номер клетки, где отрезок начинается.
    first_cell: u32,
    /// Растут ли номера клеток по ходу отрезка.
    is_forward: bool,
    /// Сколько границ клеток отрезок пересекает по этой оси.
    borders: u32,
    /// Длина отрезка вдоль оси, не меньше нуля.
    length: i128,
    /// Расстояние от начала отрезка до первой границы по ходу.
    first_border: i128,
}

/// Размер клетки в долях `Fixed`.
fn cell_size_raw() -> i128 {
    i128::from(Fixed::from_int(CELL_SIZE).raw())
}

/// Разбирает отрезок по одной оси: от координаты `from` в клетке
/// `from_cell` до координаты `to` в клетке `to_cell`.
fn axis_walk(from: Fixed, to: Fixed, from_cell: u32, to_cell: u32) -> AxisWalk {
    let start = i128::from(from.raw());
    let end = i128::from(to.raw());
    let near_edge = i128::from(from_cell) * cell_size_raw();
    let is_forward = to_cell >= from_cell;
    let first_border = if is_forward {
        near_edge + cell_size_raw() - start
    } else {
        start - near_edge
    };
    AxisWalk {
        first_cell: from_cell,
        is_forward,
        borders: from_cell.abs_diff(to_cell),
        length: (end - start).abs(),
        first_border,
    }
}

impl AxisWalk {
    /// Расстояние вдоль оси до следующей границы, когда `passed` границ
    /// уже пройдено.
    fn distance_to_border(&self, passed: u32) -> i128 {
        self.first_border + i128::from(passed) * cell_size_raw()
    }

    /// Номер клетки, в которой отрезок оказывается, пройдя `passed`
    /// границ. `passed` не больше `borders`, поэтому клетка лежит между
    /// началом и концом отрезка, то есть внутри карты.
    fn cell_after(&self, passed: u32) -> u32 {
        if self.is_forward {
            self.first_cell + passed
        } else {
            self.first_cell - passed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_smoothing::has_line_of_sight;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    /// Точка с координатами в четвертях единицы: `quarters(5, 2)` это
    /// (1,25; 0,5). Клетка это 8 четвертей.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    #[test]
    fn way_on_an_empty_map_is_clear() {
        let map = Map::new(5, 4);
        assert!(is_straight_way_clear(&map, quarters(1, 1), quarters(37, 2)));
        assert!(is_straight_way_clear(&map, quarters(1, 1), quarters(1, 30)));
        assert!(is_straight_way_clear(
            &map,
            quarters(39, 31),
            quarters(3, 1)
        ));
        assert!(is_straight_way_clear(
            &map,
            quarters(3, 30),
            quarters(35, 1)
        ));
    }

    #[test]
    fn points_in_one_passable_cell_see_each_other() {
        let map = map_from(&["#.#"]);
        assert!(is_straight_way_clear(&map, quarters(9, 1), quarters(15, 7)));
        // И точка саму себя.
        assert!(is_straight_way_clear(&map, quarters(9, 1), quarters(9, 1)));
    }

    #[test]
    fn wall_on_the_way_blocks_it() {
        // Стена это x от 4 до 6.
        let map = map_from(&["..#.."]);
        assert!(!is_straight_way_clear(
            &map,
            quarters(2, 4),
            quarters(38, 4)
        ));
        assert!(!is_straight_way_clear(
            &map,
            quarters(38, 4),
            quarters(2, 4)
        ));
        // До стены дорога есть.
        assert!(is_straight_way_clear(&map, quarters(2, 4), quarters(15, 4)));
    }

    #[test]
    fn small_shift_decides_whether_the_way_touches_a_corner() {
        // Стена это x от 2 до 4 и y от 2 до 4. Юнит в (1, 1) идёт вправо
        // под ней; её правый нижний угол это (4, 2).
        let map = map_from(&[".#.", "..."]);
        let from = quarters(4, 4);
        // В (5; 2,25): при x = 4 высота 1,94, прошёл под углом.
        assert!(is_straight_way_clear(&map, from, quarters(20, 9)));
        // В (5; 2,5): при x = 4 высота 2,125, задел стену. Клетки начала
        // и конца те же, что строкой выше: по клеткам разницы не видно.
        assert!(!is_straight_way_clear(&map, from, quarters(20, 10)));
    }

    #[test]
    fn way_exactly_through_a_corner_needs_both_side_cells() {
        // Из (1,5; 1,5) в (3,5; 3,5): ровно через угол (2, 2).
        let from = quarters(6, 6);
        let to = quarters(14, 14);
        assert!(is_straight_way_clear(&map_from(&["..", ".."]), from, to));
        assert!(!is_straight_way_clear(&map_from(&["#.", ".."]), from, to));
        assert!(!is_straight_way_clear(&map_from(&["..", ".#"]), from, to));
    }

    #[test]
    fn unit_pressed_to_a_wall_can_go_along_it() {
        // Стена это x от 0 до 2, юнит стоит ровно на её границе, x = 2.
        let map = map_from(&["#.", "#.", "#."]);
        assert!(is_straight_way_clear(&map, quarters(8, 1), quarters(8, 23)));
        assert!(is_straight_way_clear(&map, quarters(8, 23), quarters(8, 1)));
        assert!(is_straight_way_clear(
            &map,
            quarters(8, 1),
            quarters(12, 23)
        ));
        // А в стену нельзя.
        assert!(!is_straight_way_clear(
            &map,
            quarters(8, 1),
            quarters(7, 23)
        ));
    }

    #[test]
    fn way_from_a_wall_is_never_clear() {
        let map = map_from(&["#.."]);
        assert!(!is_straight_way_clear(
            &map,
            quarters(4, 4),
            quarters(12, 4)
        ));
        assert!(!is_straight_way_clear(&map, quarters(4, 4), quarters(5, 4)));
    }

    #[test]
    fn way_to_or_from_outside_the_map_is_never_clear() {
        let map = Map::new(3, 3);
        let inside = quarters(4, 4);
        assert!(!is_straight_way_clear(&map, inside, quarters(-1, 4)));
        assert!(!is_straight_way_clear(&map, inside, quarters(4, 24)));
        assert!(!is_straight_way_clear(&map, quarters(-1, 4), inside));
    }

    /// Эталон для сверки: перебор всех клеток карты. Отрезок и квадрат
    /// клетки не касаются в двух случаях: их разделяет вертикальная или
    /// горизонтальная прямая, либо все четыре угла квадрата лежат строго
    /// по одну сторону от прямой, на которой лежит отрезок.
    fn reference_way_is_clear(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
        let (from_x, from_y) = (i128::from(from.x.raw()), i128::from(from.y.raw()));
        let (to_x, to_y) = (i128::from(to.x.raw()), i128::from(to.y.raw()));
        let cell_size = i128::from(Fixed::from_int(CELL_SIZE).raw());
        for y in 0..map.size_y() {
            for x in 0..map.size_x() {
                if map.is_passable(CellCoord { x, y }) {
                    continue;
                }
                let left = i128::from(x) * cell_size;
                let right = left + cell_size;
                let bottom = i128::from(y) * cell_size;
                let top = bottom + cell_size;
                if from_x.max(to_x) < left || from_x.min(to_x) > right {
                    continue;
                }
                if from_y.max(to_y) < bottom || from_y.min(to_y) > top {
                    continue;
                }
                let mut on_the_left = 0;
                let mut on_the_right = 0;
                for (corner_x, corner_y) in
                    [(left, bottom), (right, bottom), (left, top), (right, top)]
                {
                    let side = (to_x - from_x) * (corner_y - from_y)
                        - (to_y - from_y) * (corner_x - from_x);
                    if side > 0 {
                        on_the_left += 1;
                    }
                    if side < 0 {
                        on_the_right += 1;
                    }
                }
                if on_the_left < 4 && on_the_right < 4 {
                    return false;
                }
            }
        }
        true
    }

    /// Координата для случайной точки: нечётное число шестнадцатых
    /// внутри карты. Граница клетки это чётное число, поэтому точка
    /// никогда не лежит на границе: там эталон (он считает касание
    /// препятствием) и `cell_at` расходятся намеренно.
    fn odd_sixteenths(number: i32, size: u32) -> Fixed {
        Fixed::from_ratio(2 * (number % (16 * size as i32)) + 1, 16)
    }

    proptest! {
        /// Для центров клеток ответ тот же, что у `has_line_of_sight`.
        #[test]
        fn cell_centres_agree_with_line_of_sight(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            (from_x, from_y) in (0u32..12, 0u32..12),
            (to_x, to_y) in (0u32..12, 0u32..12),
        ) {
            let map = random_map(size_x, size_y, &walls);
            let from = CellCoord { x: from_x % size_x, y: from_y % size_y };
            let to = CellCoord { x: to_x % size_x, y: to_y % size_y };
            prop_assert_eq!(
                is_straight_way_clear(&map, map.cell_center(from), map.cell_center(to)),
                has_line_of_sight(&map, from, to)
            );
        }

        /// Для любых точек внутри клеток ответ совпадает с перебором
        /// и не зависит от направления.
        #[test]
        fn any_points_agree_with_the_reference(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            (from_x, from_y) in (0i32..192, 0i32..192),
            (to_x, to_y) in (0i32..192, 0i32..192),
        ) {
            let map = random_map(size_x, size_y, &walls);
            let from = Vec2Fixed::new(
                odd_sixteenths(from_x, size_x),
                odd_sixteenths(from_y, size_y),
            );
            let to = Vec2Fixed::new(
                odd_sixteenths(to_x, size_x),
                odd_sixteenths(to_y, size_y),
            );
            let clear = is_straight_way_clear(&map, from, to);
            prop_assert_eq!(clear, reference_way_is_clear(&map, from, to));
            prop_assert_eq!(clear, is_straight_way_clear(&map, to, from));
        }
    }
}
