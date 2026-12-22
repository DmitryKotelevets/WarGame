//! Широкая прямая: проходит ли между двумя точками не точка, а корпус.
//!
//! `is_straight_way_clear` из `straight_way.rs` пускает юнита вплотную
//! к углу стены: для неё он точка. Здесь отрезок обязан держаться
//! от стен на расстоянии `clearance` (зазор). С зазором в радиус это
//! вопрос «проедет ли корпус, не задев стен».
//!
//! Способ. Отрезок ближе всего к квадрату клетки либо в одном из своих
//! концов, либо напротив угла квадрата. Поэтому для каждой клетки стены
//! рядом с отрезком проверяются расстояния от концов отрезка до квадрата
//! и от углов квадрата до отрезка. Случай, когда отрезок проходит
//! насквозь, отсекает обычная тонкая проверка в самом начале.
//!
//! Юнит, прижатый к стене ближе зазора, не видит по широкой прямой
//! ничего. Послабления для него нет намеренно: корпус выталкивается
//! из стены каждый тик (`wall_push.rs`), и таких юнитов не остаётся.
//!
//! Точность. Расстояния сравниваются без деления и корня, квадратами,
//! а квадрат произведения координат в долях `Fixed` не помещается
//! и в `i128`. Поэтому координаты огрубляются до 1/4096 единицы. Тогда
//! координата любой карты меньше 2^24, произведение двух помещается
//! в `i64`, и только квадрат произведения считается в `i128`. Это важно
//! для скорости: деление `i128` в несколько раз дольше, а сглаживание
//! путей вызывает проверку тысячи раз за тик. Чтобы
//! огрубление и округления движения не закрывали проход, где корпус
//! касается обеих стен, есть допуск `TOUCH_TOLERANCE`.
//!
//! Функции чистые. Сглаживание и концы пути берут зазор в радиус,
//! снятие точек пути (`movement.rs`) в половину радиуса.

use crate::fixed::{FRACTION_BITS, Fixed};
use crate::map::{CELL_SIZE, CellCoord, Map};
use crate::straight_way::is_straight_way_clear;
use crate::vec2::Vec2Fixed;
use crate::wall_push::half_cell;

/// Сколько грубых долей в единице мира: 4096 это 2 в степени 12.
const COARSE_BITS: u32 = 12;
const COARSE_ONE: i64 = 1 << COARSE_BITS;

/// Сторона клетки в грубых долях.
const COARSE_CELL: i64 = CELL_SIZE as i64 * COARSE_ONE;

/// На сколько отрезок может подойти ближе зазора и всё ещё считаться
/// чистым: 1/64 единицы, полтора сантиметра.
const TOUCH_TOLERANCE: i64 = COARSE_ONE / 64;

/// Точка в грубых долях.
#[derive(Clone, Copy)]
struct CoarsePoint {
    x: i64,
    y: i64,
}

/// Проходит ли отрезок от `from` до `to` не ближе `clearance` ко всем
/// стенам. Это касается и обоих концов.
///
/// Чистая широкая прямая всегда чиста и для `is_straight_way_clear`.
/// `false`, если один из концов в стене или вне карты. Край карты это
/// не стена.
///
/// Зазор больше половины клетки это паника: с ним был бы закрыт любой
/// проход в одну клетку, и на это не рассчитан поиск пути.
pub fn is_wide_way_clear(map: &Map, from: Vec2Fixed, to: Vec2Fixed, clearance: Fixed) -> bool {
    // Зазор проверяется первым: паника не должна зависеть от карты.
    check_clearance(clearance);
    is_straight_way_clear(map, from, to) && keeps_away_from_walls(map, from, to, clearance)
}

/// Вторая половина `is_wide_way_clear`: держится ли отрезок от стен
/// на расстоянии `clearance`, если уже известно, что сам он стен
/// не касается. Отдельно, потому что для центров клеток первую половину
/// дешевле проверяет `has_line_of_sight`.
///
/// Без первой половины ответ неверен: отрезок, проходящий сквозь клетку
/// далеко от её углов, эта функция не заметит.
pub fn keeps_away_from_walls(map: &Map, from: Vec2Fixed, to: Vec2Fixed, clearance: Fixed) -> bool {
    check_clearance(clearance);
    let clearance = coarse(clearance) - TOUCH_TOLERANCE;
    let from = coarse_point(from);
    let to = coarse_point(to);

    // Клетки по рядам: в каждом ряду смотрим только те, к которым
    // отрезок подходит близко, а не весь прямоугольник между концами.
    let first_row = cell_number(from.y.min(to.y) - clearance, map.size_y());
    let last_row = cell_number(from.y.max(to.y) + clearance, map.size_y());
    for row in first_row..=last_row {
        let row_bottom = i64::from(row) * COARSE_CELL;
        let row_top = row_bottom + COARSE_CELL;
        let (left, right) = x_range(from, to, row_bottom - clearance, row_top + clearance);
        let first_column = cell_number(left - clearance, map.size_x());
        let last_column = cell_number(right + clearance, map.size_x());
        for column in first_column..=last_column {
            let cell = CellCoord { x: column, y: row };
            if !map.is_passable(cell) && !keeps_away_from_cell(from, to, cell, clearance) {
                return false;
            }
        }
    }
    true
}

/// Паника, если зазор не положительный или больше половины клетки.
fn check_clearance(clearance: Fixed) {
    if clearance <= Fixed::ZERO || clearance > half_cell() {
        panic!(
            "is_wide_way_clear: clearance must be positive and not larger than half a cell, \
             got {clearance:?}"
        );
    }
}

/// Держится ли отрезок от клетки стены на расстоянии `clearance`.
/// Отрезок клетку не пересекает: это уже проверено.
fn keeps_away_from_cell(
    from: CoarsePoint,
    to: CoarsePoint,
    cell: CellCoord,
    clearance: i64,
) -> bool {
    let left = i64::from(cell.x) * COARSE_CELL;
    let bottom = i64::from(cell.y) * COARSE_CELL;
    let right = left + COARSE_CELL;
    let top = bottom + COARSE_CELL;

    let squared_limit = clearance * clearance;
    for end in [from, to] {
        // Расстояние от конца отрезка до квадрата, по осям.
        let x = end.x - end.x.clamp(left, right);
        let y = end.y - end.y.clamp(bottom, top);
        if x * x + y * y < squared_limit {
            return false;
        }
    }
    let corners = [(left, bottom), (right, bottom), (left, top), (right, top)];
    for (x, y) in corners {
        if !passes_away_from_corner(from, to, CoarsePoint { x, y }, squared_limit) {
            return false;
        }
    }
    true
}

/// Проходит ли отрезок мимо угла `corner` не ближе, чем корень
/// из `squared_limit`. Если ближе всего к углу конец отрезка, ответ
/// `true`: концы проверяет `keeps_away_from_cell`.
fn passes_away_from_corner(
    from: CoarsePoint,
    to: CoarsePoint,
    corner: CoarsePoint,
    squared_limit: i64,
) -> bool {
    let (way_x, way_y) = (to.x - from.x, to.y - from.y);
    let (corner_x, corner_y) = (corner.x - from.x, corner.y - from.y);
    let squared_length = way_x * way_x + way_y * way_y;

    // Скалярное произведение: насколько далеко по ходу отрезка лежит
    // угол. Вне отрезка ближе всего к нему конец.
    let along = corner_x * way_x + corner_y * way_y;
    if along <= 0 || along >= squared_length {
        return true;
    }
    // Расстояние от угла до прямой это `cross / длина`. Деление
    // заменено умножением: сравниваются `cross²` и `предел² * длина²`.
    let cross = way_x * corner_y - way_y * corner_x;
    i128::from(cross) * i128::from(cross) >= i128::from(squared_limit) * i128::from(squared_length)
}

/// Между какими x лежит часть отрезка, у которой y от `low` до `high`.
/// Границы расширены на долю в каждую сторону: деление округляет.
fn x_range(from: CoarsePoint, to: CoarsePoint, low: i64, high: i64) -> (i64, i64) {
    if from.y == to.y {
        return (from.x.min(to.x), from.x.max(to.x));
    }
    let (bottom, top) = (from.y.min(to.y), from.y.max(to.y));
    // x отрезка на высоте `y`; высота зажимается в пределы отрезка.
    let x_at = |y: i64| {
        let y = y.clamp(bottom, top);
        from.x + (to.x - from.x) * (y - from.y) / (to.y - from.y)
    };
    let (first, second) = (x_at(low), x_at(high));
    (first.min(second) - 1, first.max(second) + 1)
}

/// Номер клетки по координате, зажатый в пределы карты: от 0
/// до `size - 1`.
fn cell_number(coordinate: i64, size: u32) -> u32 {
    // `div_euclid` для положительного делителя округляет вниз и у
    // отрицательных чисел; обычное `/` округлило бы к нулю.
    let number = coordinate
        .div_euclid(COARSE_CELL)
        .clamp(0, i64::from(size) - 1);
    match u32::try_from(number) {
        Ok(number) => number,
        Err(_) => panic!("is_wide_way_clear: cell number does not fit in u32"),
    }
}

fn coarse_point(point: Vec2Fixed) -> CoarsePoint {
    CoarsePoint {
        x: coarse(point.x),
        y: coarse(point.y),
    }
}

/// Число в грубых долях, округлённое до ближайшей.
fn coarse(value: Fixed) -> i64 {
    let dropped_bits = FRACTION_BITS - COARSE_BITS;
    let half = 1 << (dropped_bits - 1);
    // Сдвиг вправо отбрасывает младшие биты, то есть округляет вниз;
    // прибавленная половина превращает это в округление к ближайшему.
    (value.raw() + half) >> dropped_bits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathfinding::find_path;
    use crate::test_maps::{map_from, random_map};
    use crate::wall_push::{push_out_of_walls, wall_overlap};
    use proptest::prelude::*;

    /// Точка с координатами в четвертях единицы: `quarters(5, 2)` это
    /// (1,25; 0,5). Клетка это 8 четвертей.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    /// Одна клетка стены посреди карты 5 на 5: x и y от 4 до 6.
    fn map_with_a_block() -> Map {
        map_from(&[".....", ".....", "..#..", ".....", "....."])
    }

    fn half() -> Fixed {
        Fixed::from_ratio(1, 2)
    }

    #[test]
    fn way_on_an_empty_map_is_clear_up_to_its_edge() {
        let map = Map::new(5, 4);
        assert!(is_wide_way_clear(
            &map,
            quarters(1, 1),
            quarters(39, 31),
            Fixed::ONE
        ));
        assert!(is_wide_way_clear(
            &map,
            quarters(39, 1),
            quarters(0, 1),
            Fixed::ONE
        ));
    }

    #[test]
    fn clearance_decides_whether_the_way_past_a_side_is_clear() {
        // Стена начинается с y = 4. Прямая идёт под ней.
        let map = map_with_a_block();
        // До стены ровно 1: касание.
        assert!(is_wide_way_clear(
            &map,
            quarters(2, 12),
            quarters(38, 12),
            Fixed::ONE
        ));
        // До стены 3/4: корпус не проходит, зазор 1/2 соблюдён.
        assert!(!is_wide_way_clear(
            &map,
            quarters(2, 13),
            quarters(38, 13),
            Fixed::ONE
        ));
        assert!(is_wide_way_clear(
            &map,
            quarters(2, 13),
            quarters(38, 13),
            half()
        ));
        // Насквозь нельзя ни при каком зазоре.
        assert!(!is_wide_way_clear(
            &map,
            quarters(2, 20),
            quarters(38, 20),
            half()
        ));
    }

    #[test]
    fn slanted_way_keeps_away_from_a_corner() {
        // Прямые x + y = const идут мимо угла (4, 4). От прямой
        // x + y = 6,5 до него 1,5 / 1,41 = 1,06; от x + y = 6,75 это
        // 0,88.
        let map = map_with_a_block();
        assert!(is_wide_way_clear(
            &map,
            quarters(2, 24),
            quarters(24, 2),
            Fixed::ONE
        ));
        assert!(!is_wide_way_clear(
            &map,
            quarters(2, 25),
            quarters(25, 2),
            Fixed::ONE
        ));
        assert!(is_wide_way_clear(
            &map,
            quarters(2, 25),
            quarters(25, 2),
            half()
        ));
    }

    #[test]
    fn end_of_the_way_must_also_be_free() {
        // Вправо к стене: до неё остаётся 1, потом 3/4.
        let map = map_with_a_block();
        assert!(is_wide_way_clear(
            &map,
            quarters(2, 20),
            quarters(12, 20),
            Fixed::ONE
        ));
        assert!(!is_wide_way_clear(
            &map,
            quarters(2, 20),
            quarters(13, 20),
            Fixed::ONE
        ));
    }

    #[test]
    fn body_goes_along_the_middle_of_a_passage_one_cell_wide() {
        let map = map_from(&["#####", ".....", "#####"]);
        assert!(is_wide_way_clear(
            &map,
            quarters(1, 12),
            quarters(39, 12),
            Fixed::ONE
        ));
        assert!(!is_wide_way_clear(
            &map,
            quarters(1, 12),
            quarters(39, 14),
            Fixed::ONE
        ));
    }

    #[test]
    fn body_already_too_close_to_a_wall_has_no_clear_way() {
        // Стена сверху, от y = 4. Юнит в 1/2 от неё: корпусу не хватает,
        // зазору 1/2 хватает.
        let map = map_from(&["#####", ".....", "....."]);
        let pressed = quarters(4, 14);
        let away = quarters(36, 4);
        assert!(!is_wide_way_clear(&map, pressed, away, Fixed::ONE));
        assert!(!is_wide_way_clear(&map, away, pressed, Fixed::ONE));
        assert!(is_wide_way_clear(&map, pressed, away, half()));
        // Прямо прочь от стены: тесно только в самом начале.
        let straight_away = quarters(4, 6);
        assert!(!is_wide_way_clear(&map, pressed, straight_away, Fixed::ONE));
        // Вдоль стены, не приближаясь.
        assert!(is_wide_way_clear(&map, pressed, quarters(36, 14), half()));
    }

    #[test]
    fn way_from_or_to_a_wall_or_outside_the_map_is_never_clear() {
        let map = map_with_a_block();
        let free = quarters(4, 4);
        for bad in [quarters(20, 20), quarters(-1, 4), quarters(4, 40)] {
            assert!(!is_wide_way_clear(&map, free, bad, half()));
            assert!(!is_wide_way_clear(&map, bad, free, half()));
        }
    }

    #[test]
    fn touching_has_a_small_tolerance() {
        // Стена от y = 4, до неё 1 минус 1/100: ещё касание; минус 1/32:
        // уже нет.
        let map = map_with_a_block();
        let along = |height: Fixed| {
            let from = Vec2Fixed::new(half(), height);
            let to = Vec2Fixed::new(Fixed::from_int(9), height);
            is_wide_way_clear(&map, from, to, Fixed::ONE)
        };
        assert!(along(Fixed::from_int(3) + Fixed::from_ratio(1, 100)));
        assert!(!along(Fixed::from_int(3) + Fixed::from_ratio(1, 32)));
    }

    #[test]
    #[should_panic(expected = "clearance must be positive and not larger than half a cell")]
    fn clearance_larger_than_half_a_cell_is_a_panic() {
        is_wide_way_clear(
            &map_with_a_block(),
            quarters(4, 4),
            quarters(5, 5),
            Fixed::from_ratio(5, 4),
        );
    }

    /// Точка в шестнадцатых; остаток от деления кладёт её внутрь карты.
    fn point_on(map: &Map, x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(
            Fixed::from_ratio(x % (32 * map.size_x() as i32), 16),
            Fixed::from_ratio(y % (32 * map.size_y() as i32), 16),
        )
    }

    proptest! {
        /// Сверка с перебором: корпус ставится в 401 точку отрезка.
        /// Чистая прямая нигде не заходит в стену заметно, а закрытая
        /// где-нибудь заходит.
        #[test]
        fn answer_agrees_with_samples_of_the_way(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            (from_x, from_y) in (0i32..10_000, 0i32..10_000),
            (to_x, to_y) in (0i32..10_000, 0i32..10_000),
            is_half in proptest::bool::ANY,
        ) {
            let map = random_map(size_x, size_y, &walls);
            let clearance = if is_half { half() } else { Fixed::ONE };
            // Старт свободен: иначе прямая закрыта сразу, а это
            // проверяет отдельный тест.
            let from = push_out_of_walls(&map, point_on(&map, from_x, from_y), clearance);
            let to = point_on(&map, to_x, to_y);
            prop_assume!(wall_overlap(&map, from, clearance) < Fixed::from_ratio(1, 1000));

            let mut deepest = Fixed::ZERO;
            for part in 0..=400 {
                let sample = from + (to - from).scale(Fixed::from_ratio(part, 400));
                deepest = deepest.max(wall_overlap(&map, sample, clearance));
            }
            let clear = is_wide_way_clear(&map, from, to, clearance);
            if clear {
                prop_assert!(deepest <= Fixed::from_ratio(1, 50), "{deepest:?}");
                prop_assert!(is_straight_way_clear(&map, from, to));
            } else {
                prop_assert!(deepest >= Fixed::from_ratio(1, 100), "{deepest:?}");
            }
        }

        /// Поиск пути радиуса не знает, но каждый его шаг между центрами
        /// клеток чист для корпуса. На это рассчитывает шаг 6.12.2:
        /// менять поиск не нужно.
        #[test]
        fn every_step_of_a_found_path_is_clear_for_the_body(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            (from_x, from_y) in (0u32..12, 0u32..12),
            (to_x, to_y) in (0u32..12, 0u32..12),
        ) {
            let map = random_map(size_x, size_y, &walls);
            let from = CellCoord { x: from_x % size_x, y: from_y % size_y };
            let to = CellCoord { x: to_x % size_x, y: to_y % size_y };
            prop_assume!(map.is_passable(from));
            if let Some(cells) = find_path(&map, from, to) {
                for pair in cells.windows(2) {
                    let (first, second) = (map.cell_center(pair[0]), map.cell_center(pair[1]));
                    prop_assert!(is_wide_way_clear(&map, first, second, Fixed::ONE));
                }
            }
        }
    }
}
