//! Сглаживание пути: от лестницы клеток к точкам поворота.
//!
//! `find_path` умеет шагать только в восьми направлениях, поэтому его путь
//! по открытому месту идёт изломом: сначала по диагонали, потом по прямой.
//! `smooth_path` выбрасывает из пути лишние клетки и оставляет точки
//! поворота: между двумя соседними оставленными клетками корпус юнита
//! проходит по прямой под любым углом, не задевая стен
//! (`is_way_clear_for_body`). Функции чистые: мир они не видят.
//!
//! Прямая видимость (`has_line_of_sight`). Берётся отрезок между центрами
//! двух клеток. Он не должен касаться ни одной непроходимой клетки, даже
//! углом. Для шага по диагонали это то же правило, что у поиска пути
//! («угол не срезается»), поэтому соседние клетки пути всегда видят друг
//! друга.
//!
//! Почему хватает целых чисел. Отрезок идёт от центра клетки, границы
//! клеток он пересекает по одной: то вертикальную, то горизонтальную.
//! Вертикальную границу номер `i` (от нуля) он пересекает, пройдя долю
//! `(i + 1/2) / dx` своей длины, горизонтальную номер `j` на доле
//! `(j + 1/2) / dy`, где `dx` и `dy` это расстояние между клетками
//! по осям. Какая граница ближе, показывает сравнение двух целых
//! произведений: `(2i + 1) * dy` и `(2j + 1) * dx`. Если они равны,
//! отрезок проходит ровно через угол четырёх клеток.
//!
//! Сглаживание жадное: от опорной клетки идём по пути вперёд, пока
//! очередная клетка видна. Кратчайший путь под любым углом это не даёт:
//! за одиночным столбом может остаться лишняя точка.

use crate::map::{CellCoord, Map};
use crate::unit::UNIT_RADIUS;
use crate::wide_way::keeps_away_from_walls;

/// Можно ли пройти по прямой между центрами клеток `from` и `to`.
///
/// `false`, если отрезок касается непроходимой клетки, в том числе углом
/// и в том числе если непроходима сама `from` или `to`. Клетка видит саму
/// себя, если она проходима. Ответ не зависит от порядка клеток.
/// Клетка вне карты это паника.
pub fn has_line_of_sight(map: &Map, from: CellCoord, to: CellCoord) -> bool {
    if !map.contains(from) {
        panic_outside(map, "from", from);
    }
    if !map.contains(to) {
        panic_outside(map, "to", to);
    }
    if !map.is_passable(from) {
        return false;
    }

    // Расстояние между клетками по осям, в клетках.
    let dx = from.x.abs_diff(to.x);
    let dy = from.y.abs_diff(to.y);
    // Сколько границ клеток отрезок уже пересёк: вертикальных (шаги по x)
    // и горизонтальных (шаги по y). Всего их `dx` и `dy`.
    let mut steps_x: u32 = 0;
    let mut steps_y: u32 = 0;

    while steps_x < dx || steps_y < dy {
        // Какая граница ближе по ходу отрезка (вывод в начале файла).
        // Оба числа меньше 2 * 1024 * 1024 и помещаются в `u32`.
        // Если по одной из осей идти некуда (`dx` или `dy` это ноль)
        // или уже незачем, сравнение само выбирает другую ось.
        let to_vertical_border = (2 * steps_x + 1) * dy;
        let to_horizontal_border = (2 * steps_y + 1) * dx;

        if to_vertical_border < to_horizontal_border {
            steps_x += 1;
        } else if to_vertical_border > to_horizontal_border {
            steps_y += 1;
        } else {
            // Отрезок проходит ровно через угол четырёх клеток. Двух
            // клеток по сторонам от угла он касается, они тоже обязаны
            // быть проходимыми.
            let beside_x = cell_after_steps(from, to, steps_x + 1, steps_y);
            let beside_y = cell_after_steps(from, to, steps_x, steps_y + 1);
            if !map.is_passable(beside_x) || !map.is_passable(beside_y) {
                return false;
            }
            steps_x += 1;
            steps_y += 1;
        }

        if !map.is_passable(cell_after_steps(from, to, steps_x, steps_y)) {
            return false;
        }
    }
    true
}

/// Проедет ли по прямой между центрами клеток корпус юнита, не задев
/// стен.
///
/// Сначала тонкая прямая в целых числах: она дешевле и отсекает
/// большинство отказов. Потом зазор от стен.
pub fn is_way_clear_for_body(map: &Map, from: CellCoord, to: CellCoord) -> bool {
    has_line_of_sight(map, from, to)
        && keeps_away_from_walls(map, map.cell_center(from), map.cell_center(to), UNIT_RADIUS)
}

/// Клетка, в которой отрезок от `from` к `to` оказывается после
/// `steps_x` шагов по x и `steps_y` шагов по y в сторону `to`.
/// Шагов не больше расстояния между клетками, поэтому клетка лежит
/// в прямоугольнике между `from` и `to`, то есть внутри карты.
fn cell_after_steps(from: CellCoord, to: CellCoord, steps_x: u32, steps_y: u32) -> CellCoord {
    let x = if to.x >= from.x {
        from.x + steps_x
    } else {
        from.x - steps_x
    };
    let y = if to.y >= from.y {
        from.y + steps_y
    } else {
        from.y - steps_y
    };
    CellCoord { x, y }
}

/// Точки поворота пути: клетки из `path` в том же порядке, между соседними
/// можно пройти по прямой. Первая и последняя клетки пути сохраняются.
///
/// `path` это путь из `find_path`: соседние клетки соседствуют на сетке
/// (в отладочной сборке это проверяется). Пустой путь это паника:
/// `find_path` такого не возвращает.
pub fn smooth_path(map: &Map, path: &[CellCoord]) -> Vec<CellCoord> {
    if path.is_empty() {
        panic!("smooth_path: path is empty");
    }
    // `cfg!(debug_assertions)` это `true` в отладочной сборке и `false`
    // в выпускной: там проверка не стоит ничего.
    if cfg!(debug_assertions) {
        for pair in path.windows(2) {
            if !are_neighbours(pair[0], pair[1]) {
                panic!(
                    "smooth_path: cells ({}, {}) and ({}, {}) are not neighbours",
                    pair[0].x, pair[0].y, pair[1].x, pair[1].y
                );
            }
        }
    }

    let last = path.len() - 1;
    let mut points = vec![path[0]];
    // Номер опорной клетки в `path`: последней точки поворота.
    let mut anchor = 0;
    while anchor < last {
        // Клетка сразу за опорой принимается без проверки: это шаг,
        // который разрешил поиск пути, и корпус в нём помещается
        // (проверено тестом в `wide_way.rs`). Так путь из стены (опора
        // непроходима, из неё ничего не видно) не ломается.
        let mut next = anchor + 1;
        // Дальше идём по пути, пока очередная клетка видна из опоры.
        while next < last && is_way_clear_for_body(map, path[anchor], path[next + 1]) {
            next += 1;
        }
        points.push(path[next]);
        anchor = next;
    }
    points
}

/// Соседствуют ли две клетки на сетке: по стороне или по диагонали.
fn are_neighbours(a: CellCoord, b: CellCoord) -> bool {
    let dx = a.x.abs_diff(b.x);
    let dy = a.y.abs_diff(b.y);
    dx <= 1 && dy <= 1 && (dx, dy) != (0, 0)
}

/// Паника «клетка вне карты». `role` это `from` или `to`.
fn panic_outside(map: &Map, role: &str, cell: CellCoord) -> ! {
    panic!(
        "has_line_of_sight: {role} cell ({}, {}) is outside the map of size {} x {}",
        cell.x,
        cell.y,
        map.size_x(),
        map.size_y()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_text::parse_map;
    use crate::pathfinding::find_path;
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Карта по рисунку: строки сверху вниз, как в файле карты (верхняя
    /// строка это наибольший y). `.` проходимо, `#` препятствие.
    /// Такая же функция есть в тестах `pathfinding.rs`.
    fn map_from(rows: &[&str]) -> Map {
        let text = format!(
            "size {} {}\ncells\n{}\n",
            rows[0].len(),
            rows.len(),
            rows.join("\n")
        );
        parse_map(&text).expect("рисунок карты в тесте правильный")
    }

    // ---------- Прямая видимость ----------

    #[test]
    fn everything_is_visible_on_an_empty_map() {
        let map = map_from(&[".....", ".....", ".....", "....."]);
        // Вдоль ряда, вдоль столбца, по диагонали, под пологим углом.
        assert!(has_line_of_sight(&map, cell(0, 0), cell(4, 0)));
        assert!(has_line_of_sight(&map, cell(0, 0), cell(0, 3)));
        assert!(has_line_of_sight(&map, cell(0, 0), cell(3, 3)));
        assert!(has_line_of_sight(&map, cell(0, 0), cell(4, 1)));
        assert!(has_line_of_sight(&map, cell(4, 3), cell(1, 0)));
        assert!(has_line_of_sight(&map, cell(0, 3), cell(4, 0)));
    }

    #[test]
    fn passable_cell_sees_itself() {
        let map = map_from(&["...", "..."]);
        assert!(has_line_of_sight(&map, cell(1, 1), cell(1, 1)));
    }

    #[test]
    fn wall_on_the_segment_blocks_the_view() {
        let map = map_from(&["..#.."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(4, 0)));
        // До стены видно.
        assert!(has_line_of_sight(&map, cell(0, 0), cell(1, 0)));
    }

    #[test]
    fn impassable_end_cell_is_not_visible() {
        let map = map_from(&["...#"]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(3, 0)));
        assert!(!has_line_of_sight(&map, cell(3, 0), cell(0, 0)));
        assert!(!has_line_of_sight(&map, cell(3, 0), cell(3, 0)));
    }

    #[test]
    fn diagonal_does_not_pass_a_wall_corner() {
        // То же правило, что у поиска пути: клетка (0, 1) это стена,
        // диагональ из (0, 0) в (1, 1) задела бы её угол.
        let map = map_from(&["#.", ".."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(1, 1)));
        // Щель между двумя стенами, стоящими углом к углу.
        let map = map_from(&[".#", "#."]);
        assert!(!has_line_of_sight(&map, cell(0, 1), cell(1, 0)));
    }

    #[test]
    fn long_diagonal_checks_every_corner_it_passes() {
        // Отрезок (0, 0) -> (2, 2) проходит через углы (1, 1) и (2, 2).
        // У второго угла стоит клетка (2, 1).
        let map = map_from(&["...", "..#", "..."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(2, 2)));
        // Клетка (2, 0) в стороне от отрезка и ему не мешает.
        let map = map_from(&["...", "...", "..#"]);
        assert!(has_line_of_sight(&map, cell(0, 0), cell(2, 2)));
    }

    #[test]
    fn gentle_slope_through_a_corner() {
        // Отрезок (0, 0) -> (3, 1): от точки (0.5, 0.5) до (3.5, 1.5).
        // Высоту y = 1 он пересекает при x = 2, ровно в углу четырёх
        // клеток: (1, 0), (2, 0), (1, 1), (2, 1). Всего он касается
        // клеток (0, 0), (1, 0), (2, 0), (1, 1), (2, 1), (3, 1).
        // Клетки (0, 1) и (3, 0) остаются в стороне.
        let map = map_from(&["#...", "...#"]);
        assert!(has_line_of_sight(&map, cell(0, 0), cell(3, 1)));
        // Клетка (1, 1) касается отрезка углом.
        let map = map_from(&[".#..", "...."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(3, 1)));
        // Клетка (2, 0) тоже.
        let map = map_from(&["....", "..#."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(3, 1)));
    }

    #[test]
    fn slope_that_misses_the_corners() {
        // Отрезок (0, 0) -> (2, 1): высоту y = 1 он пересекает при
        // x = 1.5, посреди клетки. Касается клеток (0, 0), (1, 0),
        // (1, 1), (2, 1); клетки (0, 1) и (2, 0) в стороне.
        let map = map_from(&["#..", "..#"]);
        assert!(has_line_of_sight(&map, cell(0, 0), cell(2, 1)));
        assert!(has_line_of_sight(&map, cell(2, 1), cell(0, 0)));
        let map = map_from(&[".#.", "..."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(2, 1)));
        let map = map_from(&["...", ".#."]);
        assert!(!has_line_of_sight(&map, cell(0, 0), cell(2, 1)));
    }

    #[test]
    #[should_panic(
        expected = "has_line_of_sight: from cell (9, 9) is outside the map of size 4 x 3"
    )]
    fn view_from_outside_the_map_panics() {
        let map = Map::new(4, 3);
        has_line_of_sight(&map, cell(9, 9), cell(0, 0));
    }

    #[test]
    #[should_panic(expected = "has_line_of_sight: to cell (4, 0) is outside the map of size 4 x 3")]
    fn view_to_outside_the_map_panics() {
        let map = Map::new(4, 3);
        has_line_of_sight(&map, cell(0, 0), cell(4, 0));
    }

    /// Эталон для сверки: касается ли отрезок между центрами клеток
    /// `from` и `to` квадрата клетки `square` (вместе с его границей).
    ///
    /// Все координаты удвоены, чтобы центры клеток были целыми: центр
    /// клетки `x` это `2x + 1`, её края `2x` и `2x + 2`. Отрезок и квадрат
    /// не касаются в двух случаях: их разделяет вертикальная или
    /// горизонтальная прямая, либо все четыре угла квадрата лежат строго
    /// по одну сторону от прямой, на которой лежит отрезок.
    fn segment_touches_cell(from: CellCoord, to: CellCoord, square: CellCoord) -> bool {
        let from_x = 2 * i64::from(from.x) + 1;
        let from_y = 2 * i64::from(from.y) + 1;
        let to_x = 2 * i64::from(to.x) + 1;
        let to_y = 2 * i64::from(to.y) + 1;
        let left = 2 * i64::from(square.x);
        let right = left + 2;
        let bottom = 2 * i64::from(square.y);
        let top = bottom + 2;

        if from_x.max(to_x) < left || from_x.min(to_x) > right {
            return false;
        }
        if from_y.max(to_y) < bottom || from_y.min(to_y) > top {
            return false;
        }

        let mut corners_on_the_left = 0;
        let mut corners_on_the_right = 0;
        for (corner_x, corner_y) in [(left, bottom), (right, bottom), (left, top), (right, top)] {
            // Знак этого числа говорит, с какой стороны от прямой лежит
            // угол; ноль значит, что угол на самой прямой.
            let side =
                (to_x - from_x) * (corner_y - from_y) - (to_y - from_y) * (corner_x - from_x);
            if side > 0 {
                corners_on_the_left += 1;
            }
            if side < 0 {
                corners_on_the_right += 1;
            }
        }
        corners_on_the_left < 4 && corners_on_the_right < 4
    }

    /// Эталонная видимость: перебор всех клеток карты.
    fn reference_line_of_sight(map: &Map, from: CellCoord, to: CellCoord) -> bool {
        for y in 0..map.size_y() {
            for x in 0..map.size_x() {
                let square = cell(x, y);
                if !map.is_passable(square) && segment_touches_cell(from, to, square) {
                    return false;
                }
            }
        }
        true
    }

    #[test]
    fn reference_agrees_with_hand_counted_cells() {
        // Сам эталон тоже проверен: на отрезке (0, 0) -> (3, 1), клетки
        // которого посчитаны руками в тесте выше.
        let from = cell(0, 0);
        let to = cell(3, 1);
        for touched in [
            cell(0, 0),
            cell(1, 0),
            cell(2, 0),
            cell(1, 1),
            cell(2, 1),
            cell(3, 1),
        ] {
            assert!(segment_touches_cell(from, to, touched), "{touched:?}");
        }
        for aside in [cell(0, 1), cell(3, 0), cell(4, 1), cell(0, 2)] {
            assert!(!segment_touches_cell(from, to, aside), "{aside:?}");
        }
    }

    /// Случайная карта: размеры и список чисел от 0 до 9 на каждую
    /// клетку; меньше 3 значит стена, то есть стен около 30%.
    fn random_map(size_x: u32, size_y: u32, walls: &[u8]) -> Map {
        let mut map = Map::new(size_x, size_y);
        for y in 0..size_y {
            for x in 0..size_x {
                let wall = walls[(y * 12 + x) as usize] < 3;
                map.set_passable(cell(x, y), !wall);
            }
        }
        map
    }

    proptest! {
        /// На случайной карте видимость совпадает с эталоном и не зависит
        /// от направления.
        #[test]
        fn line_of_sight_matches_the_reference_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            from_x in 0u32..12,
            from_y in 0u32..12,
            to_x in 0u32..12,
            to_y in 0u32..12,
        ) {
            let map = random_map(size_x, size_y, &walls);
            // Остаток от деления кладёт клетку внутрь карты любого размера.
            let from = cell(from_x % size_x, from_y % size_y);
            let to = cell(to_x % size_x, to_y % size_y);

            let visible = has_line_of_sight(&map, from, to);
            prop_assert_eq!(visible, reference_line_of_sight(&map, from, to));
            prop_assert_eq!(visible, has_line_of_sight(&map, to, from));
        }
    }

    // ---------- Сглаживание ----------

    #[test]
    fn straight_path_becomes_two_points() {
        let map = map_from(&["....."]);
        let path = find_path(&map, cell(0, 0), cell(4, 0)).expect("путь есть");
        assert_eq!(path.len(), 5);
        assert_eq!(smooth_path(&map, &path), vec![cell(0, 0), cell(4, 0)]);
    }

    #[test]
    fn diagonal_path_becomes_two_points() {
        let map = map_from(&["....", "....", "....", "...."]);
        let path = find_path(&map, cell(0, 0), cell(3, 3)).expect("путь есть");
        assert_eq!(smooth_path(&map, &path), vec![cell(0, 0), cell(3, 3)]);
    }

    #[test]
    fn bend_in_the_open_is_removed() {
        // Путь из теста 4.7: шаг по диагонали, потом два шага по прямой.
        let map = map_from(&["....", "...."]);
        let path = find_path(&map, cell(0, 0), cell(3, 1)).expect("путь есть");
        assert_eq!(path.len(), 4);
        assert_eq!(smooth_path(&map, &path), vec![cell(0, 0), cell(3, 1)]);

        // Путь подлиннее, написан руками: два шага по диагонали
        // и четыре по прямой.
        let map = map_from(&[".......", ".......", "......."]);
        let path = [
            cell(0, 0),
            cell(1, 1),
            cell(2, 2),
            cell(3, 2),
            cell(4, 2),
            cell(5, 2),
            cell(6, 2),
        ];
        assert_eq!(smooth_path(&map, &path), vec![cell(0, 0), cell(6, 2)]);
    }

    #[test]
    fn path_of_one_or_two_cells_stays_as_it_is() {
        let map = map_from(&["...", "..."]);
        assert_eq!(smooth_path(&map, &[cell(1, 1)]), vec![cell(1, 1)]);
        assert_eq!(
            smooth_path(&map, &[cell(0, 0), cell(1, 1)]),
            vec![cell(0, 0), cell(1, 1)]
        );
    }

    #[test]
    #[should_panic(expected = "smooth_path: path is empty")]
    fn empty_path_panics() {
        let map = Map::new(4, 3);
        smooth_path(&map, &[]);
    }

    // Проверка есть только в отладочной сборке, поэтому и тест тоже.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "smooth_path: cells (0, 0) and (2, 0) are not neighbours")]
    fn path_with_a_jump_panics_in_debug() {
        let map = Map::new(4, 3);
        smooth_path(&map, &[cell(0, 0), cell(2, 0), cell(3, 0)]);
    }

    #[test]
    fn turning_points_stay_at_the_end_of_a_wall() {
        // Карта и путь из теста 4.7: обход стены слева, шесть шагов
        // по сторонам.
        let map = map_from(&[".......", ".####..", "......."]);
        let path = find_path(&map, cell(2, 0), cell(2, 2)).expect("путь есть");
        assert_eq!(
            path,
            vec![
                cell(2, 0),
                cell(1, 0),
                cell(0, 0),
                cell(0, 1),
                cell(0, 2),
                cell(1, 2),
                cell(2, 2),
            ]
        );
        // Из (2, 0) клетка (0, 1) не видна: отрезок пересекает высоту
        // y = 1 при x = 1.5, внутри клетки стены (1, 1). Поэтому первая
        // точка поворота это (0, 0). Из неё не видна (1, 2): отрезок
        // пересекает x = 1 при y = 1.5, это край той же клетки стены.
        // Вторая точка поворота (0, 2).
        assert_eq!(
            smooth_path(&map, &path),
            vec![cell(2, 0), cell(0, 0), cell(0, 2), cell(2, 2)]
        );
    }

    #[test]
    fn path_out_of_a_wall_keeps_its_second_cell() {
        // Старт (0, 1) стоит в стене: из него ничего не видно. Вторая
        // клетка пути принимается без проверки, дальше как обычно.
        let map = map_from(&["....", "#...", "...."]);
        let path = find_path(&map, cell(0, 1), cell(3, 1)).expect("из стены можно выйти");
        assert_eq!(path, vec![cell(0, 1), cell(1, 1), cell(2, 1), cell(3, 1)]);
        assert_eq!(
            smooth_path(&map, &path),
            vec![cell(0, 1), cell(1, 1), cell(3, 1)]
        );
    }

    /// Идут ли клетки `points` в `path` в том же порядке (возможно,
    /// с пропусками).
    fn keeps_the_order_of(points: &[CellCoord], path: &[CellCoord]) -> bool {
        let mut position = 0;
        for point in points {
            // Ищем точку дальше по пути от места, где нашли предыдущую.
            match path[position..].iter().position(|c| c == point) {
                Some(offset) => position += offset + 1,
                None => return false,
            }
        }
        true
    }

    /// Правила, верные для любого сглаженного пути.
    fn assert_smoothed_is_valid(map: &Map, path: &[CellCoord], smoothed: &[CellCoord]) {
        assert_eq!(smoothed.first(), path.first(), "начало пути изменилось");
        assert_eq!(smoothed.last(), path.last(), "конец пути изменился");
        assert!(smoothed.len() <= path.len(), "точек стало больше");
        assert!(keeps_the_order_of(smoothed, path), "порядок точек нарушен");
        for (number, pair) in smoothed.windows(2).enumerate() {
            // Из старта в стене ничего не видно: первая пара это шаг
            // из стены, он разрешён без проверки.
            if number == 0 && !map.is_passable(pair[0]) {
                assert_eq!(pair[1], path[1], "из стены выходят в соседнюю клетку");
                continue;
            }
            assert!(
                has_line_of_sight(map, pair[0], pair[1]),
                "между {:?} и {:?} нет прямой видимости",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn path_on_the_example_map_gets_shorter() {
        let text = include_str!("../../../maps/example.txt");
        let map = parse_map(text).expect("файл карты из репозитория правильный");
        let path = find_path(&map, cell(0, 4), cell(15, 4)).expect("путь есть");
        let smoothed = smooth_path(&map, &path);
        assert_smoothed_is_valid(&map, &path, &smoothed);
        // В пути шестнадцать клеток. Напрямую цель не видна: мешает
        // стена. Значит, точек поворота больше двух, но заметно меньше,
        // чем клеток.
        assert_eq!(path.len(), 16);
        assert!(smoothed.len() > 2, "{smoothed:?}");
        assert!(smoothed.len() <= 5, "{smoothed:?}");
    }

    proptest! {
        /// Путь из `find_path` на случайной карте после сглаживания
        /// остаётся правильным.
        #[test]
        fn smoothed_path_is_valid_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            start_x in 0u32..12,
            start_y in 0u32..12,
            goal_x in 0u32..12,
            goal_y in 0u32..12,
        ) {
            let map = random_map(size_x, size_y, &walls);
            let start = cell(start_x % size_x, start_y % size_y);
            let goal = cell(goal_x % size_x, goal_y % size_y);

            if let Some(path) = find_path(&map, start, goal) {
                let smoothed = smooth_path(&map, &path);
                assert_smoothed_is_valid(&map, &path, &smoothed);
                // Тот же запрос ещё раз даёт тот же результат.
                prop_assert_eq!(smooth_path(&map, &path), smoothed);
            }
        }
    }
}
