//! Поиск пути по сетке карты: алгоритм A*.
//!
//! `find_path` получает карту, клетку старта и клетку цели и возвращает
//! кратчайший путь: клетки по порядку от старта до цели. Функция чистая:
//! мир она не видит и ничего не меняет. К движению юнитов её подключает
//! отдельный шаг.
//!
//! Как работает A*. У каждой достигнутой клетки есть стоимость пути
//! до неё от старта. Из достигнутых клеток каждый раз берётся та, у которой
//! наименьшая оценка: «пройдено до неё» плюс «осталось до цели, если бы
//! препятствий не было». От неё поиск шагает к соседям. Оценка остатка
//! никогда не завышает настоящую длину, поэтому первой до цели доходит
//! кратчайший путь.
//!
//! Правила движения:
//! - восемь направлений; шаг по стороне стоит 10, по диагонали 14
//!   (корень из двух, умноженный на 10 и округлённый). Стоимости целые;
//! - шаг по диагонали разрешён, только если обе клетки по сторонам
//!   от него проходимы: юнит шириной в клетку иначе задел бы угол стены;
//! - высота клеток не учитывается.
//!
//! Детерминизм. Очередь клеток упорядочена по тройке чисел (оценка,
//! остаток пути, номер клетки). Тройки двух записей никогда не равны,
//! поэтому порядок выбора не зависит от того, как куча устроена внутри:
//! один и тот же запрос всегда даёт один и тот же путь. При равной
//! оценке выигрывает клетка ближе к цели, и поиск меньше расползается
//! вширь.
//!
//! На каждый запрос создаются три списка длиной в число клеток карты.
//! Повторное использование памяти и предел работы на тик это шаг 4.11.

// `BinaryHeap` это куча: очередь, из которой всегда достаётся наибольший
// элемент. `Reverse` переворачивает сравнение, и достаётся наименьший.
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::map::{CellCoord, Map};

/// Стоимость шага в соседнюю клетку по стороне.
pub const STRAIGHT_COST: u32 = 10;

/// Стоимость шага по диагонали.
pub const DIAGONAL_COST: u32 = 14;

/// Стоимость пути до клетки, до которой поиск ещё не дошёл. Больше
/// любой настоящей стоимости: путь через все клетки самой большой карты
/// стоит меньше 15 миллионов.
const NOT_REACHED: u32 = u32::MAX;

/// Восемь направлений шага: сдвиг по x и по y. Сначала по сторонам,
/// потом по диагоналям.
const DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// Запись в очереди: клетка, до которой поиск дошёл, но от которой ещё
/// не шагал.
///
/// `derive(PartialOrd, Ord)` сравнивает записи по полям в том порядке,
/// в каком они объявлены: сначала оценка, при равной оценке остаток пути,
/// при равном остатке номер клетки. Порядок полей здесь это и есть
/// правило выбора, менять его нельзя.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct QueueEntry {
    /// Пройдено до клетки плюс оценка остатка пути.
    estimate: u32,
    /// Оценка остатка пути от клетки до цели.
    remaining: u32,
    /// Номер клетки: `y * size_x + x`.
    cell_number: u32,
}

/// Кратчайший путь от клетки `start` до клетки `goal`.
///
/// Путь это клетки по порядку, первая `start`, последняя `goal`. Если
/// `start` и `goal` совпадают, в пути одна клетка. `None`: пути нет.
///
/// Непроходимая цель это `None`. Непроходимый старт не мешает: юнит,
/// оказавшийся в стене, должен суметь из неё выйти. Клетка вне карты
/// это паника: вызывающий получает клетки из `Map::cell_at`.
pub fn find_path(map: &Map, start: CellCoord, goal: CellCoord) -> Option<Vec<CellCoord>> {
    if !map.contains(start) {
        panic_outside(map, "start", start);
    }
    if !map.contains(goal) {
        panic_outside(map, "goal", goal);
    }
    if !map.is_passable(goal) {
        return None;
    }

    let cell_count = map.size_x() as usize * map.size_y() as usize;
    // Три списка, по записи на клетку, под номером клетки.
    // Стоимость лучшего найденного пути от старта до клетки.
    let mut cost: Vec<u32> = vec![NOT_REACHED; cell_count];
    // Номер клетки, из которой в эту пришли лучшим путём. По этим
    // записям путь восстанавливается от цели назад.
    let mut came_from: Vec<Option<u32>> = vec![None; cell_count];
    // От клетки уже шагали: путь до неё окончательный.
    let mut done: Vec<bool> = vec![false; cell_count];

    let start_number = cell_number(map, start);
    let goal_number = cell_number(map, goal);
    cost[start_number as usize] = 0;

    let mut queue = BinaryHeap::new();
    let start_remaining = remaining_cost(start, goal);
    queue.push(Reverse(QueueEntry {
        estimate: start_remaining,
        remaining: start_remaining,
        cell_number: start_number,
    }));

    // `pop` достаёт запись с наименьшей тройкой; когда очередь пуста,
    // возвращает `None`, и цикл кончается.
    while let Some(Reverse(entry)) = queue.pop() {
        let number = entry.cell_number as usize;
        if done[number] {
            // Устаревшая запись: к этой клетке потом нашёлся путь короче,
            // и от неё уже шагали по более ранней записи.
            continue;
        }
        done[number] = true;

        if entry.cell_number == goal_number {
            return Some(path_back(map, &came_from, goal_number));
        }

        let cell = cell_from_number(map, entry.cell_number);
        for (dx, dy) in DIRECTIONS {
            let Some(next) = neighbour(map, cell, dx, dy) else {
                // За краем карты.
                continue;
            };
            if !map.is_passable(next) {
                continue;
            }
            let diagonal = dx != 0 && dy != 0;
            if diagonal && cuts_a_corner(map, cell, next) {
                continue;
            }

            let step_cost = if diagonal {
                DIAGONAL_COST
            } else {
                STRAIGHT_COST
            };
            let new_cost = cost[number] + step_cost;
            let next_number = cell_number(map, next);
            // Строго меньше: при равной стоимости остаётся путь,
            // найденный первым.
            if new_cost < cost[next_number as usize] {
                cost[next_number as usize] = new_cost;
                came_from[next_number as usize] = Some(entry.cell_number);
                let remaining = remaining_cost(next, goal);
                queue.push(Reverse(QueueEntry {
                    estimate: new_cost + remaining,
                    remaining,
                    cell_number: next_number,
                }));
            }
        }
    }

    // Очередь опустела: обойдено всё, куда можно дойти, цели там нет.
    None
}

/// Оценка остатка пути: его длина, если бы между клетками не было
/// препятствий. По диагонали идём, пока не сравняемся с целью по одной
/// оси (`min` шагов по 14), остальное по прямой (`max - min` шагов по 10).
fn remaining_cost(from: CellCoord, goal: CellCoord) -> u32 {
    let dx = from.x.abs_diff(goal.x);
    let dy = from.y.abs_diff(goal.y);
    let diagonal_steps = dx.min(dy);
    let straight_steps = dx.max(dy) - diagonal_steps;
    diagonal_steps * DIAGONAL_COST + straight_steps * STRAIGHT_COST
}

/// Срезает ли шаг по диагонали из `from` в `to` угол препятствия:
/// непроходима хотя бы одна из двух клеток по сторонам от шага.
fn cuts_a_corner(map: &Map, from: CellCoord, to: CellCoord) -> bool {
    // Обе клетки лежат внутри карты: их координаты взяты у `from` и `to`.
    let beside_x = CellCoord { x: to.x, y: from.y };
    let beside_y = CellCoord { x: from.x, y: to.y };
    !map.is_passable(beside_x) || !map.is_passable(beside_y)
}

/// Соседняя клетка со сдвигом (`dx`, `dy`) или `None`, если она за краем
/// карты.
fn neighbour(map: &Map, cell: CellCoord, dx: i32, dy: i32) -> Option<CellCoord> {
    // `checked_add_signed` прибавляет число со знаком к числу без знака
    // и возвращает `None`, если результат ушёл бы ниже нуля.
    let x = cell.x.checked_add_signed(dx)?;
    let y = cell.y.checked_add_signed(dy)?;
    let next = CellCoord { x, y };
    if map.contains(next) { Some(next) } else { None }
}

/// Номер клетки в списках поиска: ряд за рядом, как в самой карте.
/// Помещается в `u32`: клеток не больше 1024 * 1024.
fn cell_number(map: &Map, cell: CellCoord) -> u32 {
    cell.y * map.size_x() + cell.x
}

/// Клетка по её номеру. Обратная к `cell_number`.
fn cell_from_number(map: &Map, number: u32) -> CellCoord {
    CellCoord {
        x: number % map.size_x(),
        y: number / map.size_x(),
    }
}

/// Путь от старта до цели по записям «откуда пришли»: от цели идём
/// назад, пока записи не кончатся (у старта её нет), потом
/// переворачиваем список.
fn path_back(map: &Map, came_from: &[Option<u32>], goal_number: u32) -> Vec<CellCoord> {
    let mut path = vec![cell_from_number(map, goal_number)];
    let mut number = goal_number;
    while let Some(previous) = came_from[number as usize] {
        path.push(cell_from_number(map, previous));
        number = previous;
    }
    path.reverse();
    path
}

/// Паника «клетка вне карты». `role` это `start` или `goal`.
/// Возвращаемый тип `!` значит, что функция не возвращается никогда.
fn panic_outside(map: &Map, role: &str, cell: CellCoord) -> ! {
    panic!(
        "find_path: {role} cell ({}, {}) is outside the map of size {} x {}",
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
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Карта по рисунку: строки сверху вниз, как в файле карты (верхняя
    /// строка это наибольший y). `.` проходимо, `#` препятствие.
    fn map_from(rows: &[&str]) -> Map {
        let text = format!(
            "size {} {}\ncells\n{}\n",
            rows[0].len(),
            rows.len(),
            rows.join("\n")
        );
        parse_map(&text).expect("рисунок карты в тесте правильный")
    }

    /// Рисунок карты с путём: клетки пути отмечены `*`, остальное как
    /// в `map_from`. Сравнивать путь рисунком нагляднее, чем списком.
    fn picture(map: &Map, path: &[CellCoord]) -> Vec<String> {
        let mut rows = Vec::new();
        for y in (0..map.size_y()).rev() {
            let mut row = String::new();
            for x in 0..map.size_x() {
                let symbol = if path.contains(&cell(x, y)) {
                    '*'
                } else if map.is_passable(cell(x, y)) {
                    '.'
                } else {
                    '#'
                };
                row.push(symbol);
            }
            rows.push(row);
        }
        rows
    }

    /// Можно ли шагнуть из клетки в клетку: они соседи, клетка назначения
    /// проходима, шаг по диагонали не срезает угол. Написано отдельно
    /// от `find_path`, чтобы проверять его, а не повторять.
    fn step_is_allowed(map: &Map, from: CellCoord, to: CellCoord) -> bool {
        let dx = from.x.abs_diff(to.x);
        let dy = from.y.abs_diff(to.y);
        if dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
            return false;
        }
        if !map.is_passable(to) {
            return false;
        }
        if dx == 1 && dy == 1 {
            // Две клетки по сторонам от диагонали.
            return map.is_passable(cell(to.x, from.y)) && map.is_passable(cell(from.x, to.y));
        }
        true
    }

    /// Стоимость пути: сумма стоимостей его шагов.
    fn path_cost(path: &[CellCoord]) -> u32 {
        let mut cost = 0;
        for pair in path.windows(2) {
            let diagonal = pair[0].x != pair[1].x && pair[0].y != pair[1].y;
            cost += if diagonal {
                DIAGONAL_COST
            } else {
                STRAIGHT_COST
            };
        }
        cost
    }

    /// Проверяет, что путь ведёт от `start` до `goal` разрешёнными шагами.
    fn assert_path_is_valid(map: &Map, path: &[CellCoord], start: CellCoord, goal: CellCoord) {
        assert_eq!(path.first(), Some(&start), "путь начинается не там");
        assert_eq!(path.last(), Some(&goal), "путь кончается не там");
        for pair in path.windows(2) {
            assert!(
                step_is_allowed(map, pair[0], pair[1]),
                "шаг {:?} -> {:?} запрещён",
                pair[0],
                pair[1]
            );
        }
    }

    /// Путь, который обязан существовать.
    fn path_in(map: &Map, start: CellCoord, goal: CellCoord) -> Vec<CellCoord> {
        let path = find_path(map, start, goal).expect("путь должен быть");
        assert_path_is_valid(map, &path, start, goal);
        path
    }

    #[test]
    fn straight_path_along_a_row() {
        let map = map_from(&["....."]);
        let path = path_in(&map, cell(0, 0), cell(4, 0));
        assert_eq!(picture(&map, &path), ["*****"]);
        assert_eq!(path.len(), 5);
        assert_eq!(path_cost(&path), 40);
    }

    #[test]
    fn straight_path_along_a_column_and_back() {
        let map = map_from(&[".", ".", ".", "."]);
        let up = path_in(&map, cell(0, 0), cell(0, 3));
        assert_eq!(up, vec![cell(0, 0), cell(0, 1), cell(0, 2), cell(0, 3)]);
        let down = path_in(&map, cell(0, 3), cell(0, 0));
        assert_eq!(down, vec![cell(0, 3), cell(0, 2), cell(0, 1), cell(0, 0)]);
    }

    #[test]
    fn diagonal_path_costs_14_a_step() {
        let map = map_from(&["....", "....", "....", "...."]);
        let path = path_in(&map, cell(0, 0), cell(3, 3));
        assert_eq!(picture(&map, &path), ["...*", "..*.", ".*..", "*..."]);
        assert_eq!(path_cost(&path), 42);
    }

    #[test]
    fn path_to_the_same_cell_is_that_cell() {
        let map = map_from(&["...", "..."]);
        assert_eq!(
            find_path(&map, cell(1, 1), cell(1, 1)),
            Some(vec![cell(1, 1)])
        );
    }

    #[test]
    fn path_goes_through_the_gap_in_a_wall() {
        let map = map_from(&["..#..", "..#..", ".....", "..#.."]);
        let path = path_in(&map, cell(0, 3), cell(4, 3));
        // Проход это клетка (2, 1). Войти в него по диагонали нельзя:
        // мешают клетки стены сверху и снизу.
        for gap_cell in [cell(1, 1), cell(2, 1), cell(3, 1)] {
            assert!(path.contains(&gap_cell), "{gap_cell:?}");
        }
        // Два шага до (1, 1): 10 + 14. Два шага через проход: 10 + 10.
        // Два шага обратно наверх: 14 + 10.
        assert_eq!(path_cost(&path), 68);
    }

    #[test]
    fn diagonal_step_does_not_cut_a_corner() {
        // Из (0, 0) в (1, 1) по диагонали нельзя: клетка (0, 1) это стена.
        let map = map_from(&["#.", ".."]);
        let path = path_in(&map, cell(0, 0), cell(1, 1));
        assert_eq!(picture(&map, &path), ["#*", "**"]);
        assert_eq!(path_cost(&path), 20);
    }

    #[test]
    fn there_is_no_path_through_a_slit_between_two_corners() {
        // Две стены стоят углом к углу. Между ними только диагональ,
        // и она срезала бы оба угла.
        let map = map_from(&[".#", "#."]);
        assert_eq!(find_path(&map, cell(1, 0), cell(0, 1)), None);
    }

    /// Комната без входа посреди карты.
    fn closed_room() -> Map {
        map_from(&[".....", ".###.", ".#.#.", ".###.", "....."])
    }

    #[test]
    fn goal_in_a_closed_room_has_no_path() {
        let map = closed_room();
        assert_eq!(find_path(&map, cell(0, 0), cell(2, 2)), None);
        // И изнутри наружу тоже.
        assert_eq!(find_path(&map, cell(2, 2), cell(0, 0)), None);
    }

    #[test]
    fn impassable_goal_has_no_path() {
        let map = closed_room();
        assert_eq!(find_path(&map, cell(0, 0), cell(1, 1)), None);
        // Даже если старт это та же самая клетка.
        assert_eq!(find_path(&map, cell(1, 1), cell(1, 1)), None);
    }

    #[test]
    fn unit_standing_in_a_wall_can_walk_out() {
        let map = closed_room();
        // Старт это угол стены комнаты.
        let path = find_path(&map, cell(1, 1), cell(0, 0)).expect("из стены можно выйти");
        assert_eq!(path, vec![cell(1, 1), cell(0, 0)]);
        // Но пройти сквозь стену дальше нельзя.
        assert_eq!(find_path(&map, cell(1, 1), cell(2, 2)), None);
    }

    #[test]
    fn shorter_of_two_ways_around_a_wall_is_chosen() {
        // Слева стену обойти ближе (60), чем справа (80).
        let map = map_from(&[".......", ".####..", "......."]);
        let path = path_in(&map, cell(2, 0), cell(2, 2));
        assert_eq!(picture(&map, &path), ["***....", "*####..", "***...."]);
        assert_eq!(path_cost(&path), 60);
    }

    #[test]
    fn among_equal_paths_the_choice_is_fixed() {
        // От (0, 0) до (3, 1) кратчайших путей три: шаг по диагонали
        // можно сделать первым, вторым или третьим. Правило порядка
        // выбирает один и тот же. Это эталон: рисунок меняется только
        // с согласия автора.
        let map = map_from(&["....", "...."]);
        let path = path_in(&map, cell(0, 0), cell(3, 1));
        assert_eq!(path_cost(&path), 34);
        // Из клеток с равной оценкой первой берётся та, что ближе
        // к цели: после шага по диагонали до цели остаётся 20, после
        // шага вправо 24. Поэтому диагональ идёт первой.
        assert_eq!(picture(&map, &path), [".***", "*..."]);
    }

    #[test]
    fn same_request_gives_the_same_path() {
        let map = map_from(&["........", "..##....", "...#..#.", ".#....#.", "........"]);
        let first = find_path(&map, cell(0, 0), cell(7, 4));
        let second = find_path(&map, cell(0, 0), cell(7, 4));
        assert!(first.is_some());
        assert_eq!(first, second);
    }

    #[test]
    fn way_there_and_way_back_cost_the_same() {
        let map = map_from(&["........", "..##....", "...#..#.", ".#....#.", "........"]);
        let there = path_in(&map, cell(0, 0), cell(7, 4));
        let back = path_in(&map, cell(7, 4), cell(0, 0));
        assert_eq!(path_cost(&there), path_cost(&back));
    }

    #[test]
    #[should_panic(expected = "find_path: start cell (9, 9) is outside the map of size 4 x 3")]
    fn start_outside_the_map_panics() {
        let map = Map::new(4, 3);
        find_path(&map, cell(9, 9), cell(0, 0));
    }

    #[test]
    #[should_panic(expected = "find_path: goal cell (4, 0) is outside the map of size 4 x 3")]
    fn goal_outside_the_map_panics() {
        let map = Map::new(4, 3);
        find_path(&map, cell(0, 0), cell(4, 0));
    }

    #[test]
    fn path_on_the_example_map_goes_through_the_gap() {
        let text = include_str!("../../../maps/example.txt");
        let map = parse_map(text).expect("файл карты из репозитория правильный");
        // Старт и цель на одном ряду по разные стороны стены. Стена
        // стоит в столбце 4, проход в ней это клетка (4, 3).
        let path = path_in(&map, cell(0, 4), cell(15, 4));
        assert!(path.contains(&cell(4, 3)));
        // Без стены путь стоил бы 150: пятнадцать шагов по стороне.
        // К проходу надо спуститься на ряд и потом подняться обратно:
        // два из пятнадцати шагов становятся диагональными, 13 * 10
        // + 2 * 14 = 158.
        assert_eq!(path_cost(&path), 158);
    }

    /// Эталонный поиск для сверки: волна без оценки остатка пути
    /// (алгоритм Дейкстры) с выбором ближайшей клетки простым перебором.
    /// Медленный, зато очевидный. Возвращает стоимость кратчайшего пути
    /// или `None`, если цели не достичь.
    fn reference_cost(map: &Map, start: CellCoord, goal: CellCoord) -> Option<u32> {
        if !map.is_passable(goal) {
            return None;
        }
        let mut cells = Vec::new();
        for y in 0..map.size_y() {
            for x in 0..map.size_x() {
                cells.push(cell(x, y));
            }
        }
        // Для каждой клетки: стоимость пути до неё, если он уже найден.
        let mut cost: Vec<Option<u32>> = vec![None; cells.len()];
        let mut done = vec![false; cells.len()];
        let start_number = cells
            .iter()
            .position(|&c| c == start)
            .expect("старт на карте");
        cost[start_number] = Some(0);

        loop {
            // Самая дешёвая из найденных, но ещё не обработанных клеток.
            let mut nearest: Option<(usize, u32)> = None;
            for number in 0..cells.len() {
                let Some(cell_cost) = cost[number] else {
                    continue;
                };
                if done[number] {
                    continue;
                }
                let is_nearer = match nearest {
                    Some((_, nearest_cost)) => cell_cost < nearest_cost,
                    None => true,
                };
                if is_nearer {
                    nearest = Some((number, cell_cost));
                }
            }
            let (number, cell_cost) = nearest?;
            if cells[number] == goal {
                return Some(cell_cost);
            }
            done[number] = true;

            for other in 0..cells.len() {
                if !step_is_allowed(map, cells[number], cells[other]) {
                    continue;
                }
                let new_cost = cell_cost + path_cost(&[cells[number], cells[other]]);
                let is_better = match cost[other] {
                    Some(old_cost) => new_cost < old_cost,
                    None => true,
                };
                if is_better {
                    cost[other] = Some(new_cost);
                }
            }
        }
    }

    #[test]
    fn reference_search_agrees_with_hand_counted_costs() {
        // Сам эталон тоже проверен: на картах, где стоимость посчитана
        // руками в тестах выше.
        let map = map_from(&[".......", ".####..", "......."]);
        assert_eq!(reference_cost(&map, cell(2, 0), cell(2, 2)), Some(60));
        let map = map_from(&[".#", "#."]);
        assert_eq!(reference_cost(&map, cell(1, 0), cell(0, 1)), None);
    }

    proptest! {
        /// На случайной карте со случайными препятствиями путь либо
        /// правильный и кратчайший, либо его нет, и эталонный поиск
        /// с этим согласен.
        #[test]
        fn path_is_valid_and_shortest_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            // Число от 0 до 9 на каждую клетку: меньше 3 значит стена,
            // то есть стен около 30%.
            walls in prop::collection::vec(0u8..10, 144),
            start_x in 0u32..12,
            start_y in 0u32..12,
            goal_x in 0u32..12,
            goal_y in 0u32..12,
        ) {
            let mut map = Map::new(size_x, size_y);
            for y in 0..size_y {
                for x in 0..size_x {
                    let wall = walls[(y * 12 + x) as usize] < 3;
                    map.set_passable(cell(x, y), !wall);
                }
            }
            // Остаток от деления кладёт клетку внутрь карты любого размера.
            let start = cell(start_x % size_x, start_y % size_y);
            let goal = cell(goal_x % size_x, goal_y % size_y);

            let expected_cost = reference_cost(&map, start, goal);
            match find_path(&map, start, goal) {
                Some(path) => {
                    assert_path_is_valid(&map, &path, start, goal);
                    prop_assert_eq!(Some(path_cost(&path)), expected_cost);
                    // Тот же запрос ещё раз даёт тот же путь.
                    prop_assert_eq!(find_path(&map, start, goal), Some(path));
                }
                None => prop_assert_eq!(expected_cost, None),
            }
        }
    }
}
