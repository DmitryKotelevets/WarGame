//! Текстовый формат карты.
//!
//! Карта хранится в файле, который можно нарисовать и прочитать глазами:
//!
//! ```text
//! # комментарий
//! size 8 3
//! cells
//! ........
//! ..##....
//! ........
//! heights
//! 00000000
//! 00120000
//! 00000000
//! ```
//!
//! - `size <x> <y>`: размер в клетках, ровно один раз, до рисунков.
//! - `cells`: рисунок клеток. `.` это голая земля, `#` высокая стена,
//!   `=` низкая стенка (не пройти, но стрелять поверх можно), `*` кусты
//!   (можно и ходить, и стрелять). Блок обязателен.
//! - `heights`: рисунок высот. Цифра 0-9 это высота клетки в шагах
//!   по полметра (`elevation_step`). Блока может не быть: тогда карта
//!   ровная, высота везде 0.
//!
//! После заголовка рисунка идут ровно `y` строк по `x` символов. Верхняя
//! строка это дальний край карты (наибольший y): рисунок выглядит так же,
//! как карта на экране. Внутри рисунка нет ни комментариев, ни пустых
//! строк: `#` там означает препятствие. Вне рисунков всё после `#`
//! это комментарий, как в сценариях.
//!
//! Модуль разбирает текст, а не файл: симуляция с диска не читает.
//! Файл читают `tools` и клиент и передают сюда его содержимое.
//! Разбор лежит в `sim`, потому что нужен им обоим.

use crate::fixed::Fixed;
use crate::map::{CellCoord, CellObject, MAX_MAP_SIZE, Map};

/// Высота, которую в блоке `heights` означает цифра 1: полметра.
/// Функция, а не константа: `Fixed::from_ratio` нельзя вызвать
/// в объявлении константы.
pub fn elevation_step() -> Fixed {
    Fixed::from_ratio(1, 2)
}

/// Разбирает текст карты. Ошибка это готовое сообщение для человека
/// на английском, с номером строки, если ошибка в конкретной строке.
pub fn parse_map(text: &str) -> Result<Map, String> {
    let lines: Vec<&str> = text.lines().collect();

    // `None`, пока строка `size` не встретилась. Карта создаётся сразу
    // по этой строке, рисунки потом меняют в ней клетки.
    let mut map: Option<Map> = None;
    let mut cells_seen = false;
    let mut heights_seen = false;

    // Обычный `for` здесь не подходит: заголовок рисунка забирает
    // сразу несколько следующих строк, и номер строки прыгает вперёд.
    let mut index = 0;
    while index < lines.len() {
        // Люди считают строки с единицы.
        let line_number = index + 1;
        let line = lines[index];
        index += 1;

        // Отрезаем комментарий и делим остаток на слова.
        let content = match line.find('#') {
            Some(comment_start) => &line[..comment_start],
            None => line,
        };
        let words: Vec<&str> = content.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }

        match words[0] {
            "size" => {
                if words.len() != 3 {
                    return Err(format!("line {line_number}: expected 'size <x> <y>'"));
                }
                if map.is_some() {
                    return Err(format!("line {line_number}: 'size' is given twice"));
                }
                let size_x = parse_size(words[1], line_number)?;
                let size_y = parse_size(words[2], line_number)?;
                map = Some(Map::new(size_x, size_y));
            }
            "cells" => {
                if words.len() != 1 {
                    return Err(format!("line {line_number}: expected 'cells' alone"));
                }
                if cells_seen {
                    return Err(format!("line {line_number}: 'cells' is given twice"));
                }
                cells_seen = true;
                let map = map_for_picture(&mut map, "cells", line_number)?;
                let rows = picture_rows(&lines, index, "cells", map)?;
                for (row_index, row) in rows.iter().enumerate() {
                    for (column, symbol) in row.chars().enumerate() {
                        let cell = picture_cell(map, column, row_index);
                        match symbol {
                            '.' => map.set_passable(cell, true),
                            '#' => map.set_passable(cell, false),
                            '=' => map.set_object(cell, CellObject::LowWall),
                            '*' => map.set_object(cell, CellObject::Bushes),
                            other => {
                                return Err(format!(
                                    "line {}: unknown symbol '{other}' in 'cells', \
                                     expected '.', '#', '=' or '*'",
                                    index + row_index + 1
                                ));
                            }
                        }
                    }
                }
                index += rows.len();
            }
            "heights" => {
                if words.len() != 1 {
                    return Err(format!("line {line_number}: expected 'heights' alone"));
                }
                if heights_seen {
                    return Err(format!("line {line_number}: 'heights' is given twice"));
                }
                heights_seen = true;
                let map = map_for_picture(&mut map, "heights", line_number)?;
                let rows = picture_rows(&lines, index, "heights", map)?;
                for (row_index, row) in rows.iter().enumerate() {
                    for (column, symbol) in row.chars().enumerate() {
                        // `to_digit(10)` даёт цифру как число или `None`,
                        // если символ не десятичная цифра.
                        let level = match symbol.to_digit(10) {
                            Some(level) => level,
                            None => {
                                return Err(format!(
                                    "line {}: unknown symbol '{symbol}' in 'heights', \
                                     expected a digit",
                                    index + row_index + 1
                                ));
                            }
                        };
                        let level = match i32::try_from(level) {
                            Ok(level) => level,
                            Err(_) => panic!("parse_map: digit {level} does not fit in i32"),
                        };
                        let cell = picture_cell(map, column, row_index);
                        map.set_elevation(cell, Fixed::from_int(level) * elevation_step());
                    }
                }
                index += rows.len();
            }
            unknown => {
                return Err(format!("line {line_number}: unknown record '{unknown}'"));
            }
        }
    }

    let map = match map {
        Some(map) => map,
        None => return Err("map has no 'size' line".to_string()),
    };
    if !cells_seen {
        return Err("map has no 'cells' block".to_string());
    }
    Ok(map)
}

/// Размер карты по одной стороне из одного слова.
fn parse_size(word: &str, line_number: usize) -> Result<u32, String> {
    let size = match word.parse::<u32>() {
        Ok(size) => size,
        Err(_) => {
            return Err(format!(
                "line {line_number}: '{word}' is not a whole number from 0 up"
            ));
        }
    };
    if size == 0 || size > MAX_MAP_SIZE {
        return Err(format!(
            "line {line_number}: map size must be from 1 to {MAX_MAP_SIZE}, got {size}"
        ));
    }
    Ok(size)
}

/// Карта, в которую рисунок будет записывать клетки. Если строки `size`
/// ещё не было, размер рисунка неизвестен: это ошибка.
fn map_for_picture<'a>(
    map: &'a mut Option<Map>,
    block: &str,
    line_number: usize,
) -> Result<&'a mut Map, String> {
    match map {
        Some(map) => Ok(map),
        None => Err(format!(
            "line {line_number}: 'size' must come before '{block}'"
        )),
    }
}

/// Строки рисунка: `size_y` строк, начиная с `first` (номер в `lines`
/// от нуля). Проверяет, что строк хватает и что каждая нужной длины.
fn picture_rows<'a>(
    lines: &'a [&'a str],
    first: usize,
    block: &str,
    map: &Map,
) -> Result<&'a [&'a str], String> {
    let row_count = map.size_y() as usize;
    let row_length = map.size_x() as usize;

    if first + row_count > lines.len() {
        return Err(format!(
            "'{block}' needs {row_count} rows, but the file ends after {}",
            lines.len() - first
        ));
    }
    let rows = &lines[first..first + row_count];
    for (row_index, row) in rows.iter().enumerate() {
        // Считаем символы, а не байты: нелатинская буква в рисунке должна
        // дать ошибку про неизвестный символ, а не про длину.
        let length = row.chars().count();
        if length != row_length {
            return Err(format!(
                "line {}: a row of '{block}' must have {row_length} symbols, found {length}",
                first + row_index + 1
            ));
        }
    }
    Ok(rows)
}

/// Клетка карты для символа рисунка: столбец `column`, строка рисунка
/// `row_index` (обе от нуля). Верхняя строка рисунка это ряд с наибольшим
/// y, поэтому строки нумеруются навстречу рядам.
fn picture_cell(map: &Map, column: usize, row_index: usize) -> CellCoord {
    // `picture_rows` уже проверила, что рисунок не шире и не выше карты,
    // а карта не больше `MAX_MAP_SIZE`: числа помещаются в `u32`.
    let x = match u32::try_from(column) {
        Ok(x) => x,
        Err(_) => panic!("parse_map: column {column} does not fit in u32"),
    };
    let row = match u32::try_from(row_index) {
        Ok(row) => row,
        Err(_) => panic!("parse_map: row {row_index} does not fit in u32"),
    };
    CellCoord {
        x,
        y: map.size_y() - 1 - row,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Пример из описания формата в начале файла.
    const SAMPLE: &str = "\
# комментарий
size 8 3
cells
........
..##....
........
heights
00000000
00120000
00000000
";

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Карта из текста. Если разбор не удался, тест падает.
    fn map_of(text: &str) -> Map {
        match parse_map(text) {
            Ok(map) => map,
            Err(message) => panic!("карта должна разобраться, а получена ошибка: {message}"),
        }
    }

    /// Ошибка разбора текста. Если разбор удался, тест падает.
    fn error_of(text: &str) -> String {
        match parse_map(text) {
            Ok(_) => panic!("карта должна быть отвергнута"),
            Err(message) => message,
        }
    }

    #[test]
    fn sample_from_the_module_description() {
        let map = map_of(SAMPLE);
        assert_eq!(map.size_x(), 8);
        assert_eq!(map.size_y(), 3);

        let half = Fixed::from_ratio(1, 2);
        for y in 0..3 {
            for x in 0..8 {
                let wall = y == 1 && (x == 2 || x == 3);
                assert_eq!(map.is_passable(cell(x, y)), !wall, "клетка ({x}, {y})");

                let expected = if (x, y) == (2, 1) {
                    half
                } else if (x, y) == (3, 1) {
                    Fixed::ONE
                } else {
                    Fixed::ZERO
                };
                assert_eq!(map.elevation(cell(x, y)), expected, "клетка ({x}, {y})");
            }
        }
    }

    #[test]
    fn top_row_of_the_picture_is_the_far_edge() {
        let map = map_of("size 2 3\ncells\n#.\n..\n..\nheights\n00\n00\n07\n");
        // Верхняя строка рисунка: ряд y == 2.
        assert!(!map.is_passable(cell(0, 2)));
        assert!(map.is_passable(cell(0, 0)));
        // Нижняя строка рисунка: ряд y == 0. Семь шагов по полметра.
        assert_eq!(map.elevation(cell(1, 0)), Fixed::from_ratio(7, 2));
        assert_eq!(map.elevation(cell(1, 2)), Fixed::ZERO);
    }

    #[test]
    fn map_without_heights_is_flat() {
        let map = map_of("size 3 2\ncells\n.#.\n...\n");
        for y in 0..2 {
            for x in 0..3 {
                assert_eq!(map.elevation(cell(x, y)), Fixed::ZERO);
            }
        }
        assert!(!map.is_passable(cell(1, 1)));
    }

    #[test]
    fn heights_may_come_before_cells() {
        let first = map_of("size 2 1\ncells\n.#\nheights\n34\n");
        let second = map_of("size 2 1\nheights\n34\ncells\n.#\n");
        assert_eq!(first, second);
    }

    #[test]
    fn comments_and_blank_lines_outside_pictures_are_skipped() {
        let plain = map_of("size 2 1\ncells\n.#\n");
        let decorated =
            map_of("# заголовок\n\n  size 2 1   # размер\n\ncells # рисунок\n.#\n\n# конец\n");
        assert_eq!(plain, decorated);
    }

    #[test]
    fn windows_line_endings_are_accepted() {
        let unix = map_of("size 2 1\ncells\n.#\n");
        let windows = map_of("size 2 1\r\ncells\r\n.#\r\n");
        assert_eq!(unix, windows);
    }

    #[test]
    fn size_errors() {
        assert_eq!(
            error_of("cells\n..\n"),
            "line 1: 'size' must come before 'cells'"
        );
        assert_eq!(
            error_of("heights\n00\n"),
            "line 1: 'size' must come before 'heights'"
        );
        assert_eq!(error_of("# пусто\n"), "map has no 'size' line");
        assert_eq!(error_of("size 2\n"), "line 1: expected 'size <x> <y>'");
        assert_eq!(
            error_of("size 2 1\nsize 2 1\n"),
            "line 2: 'size' is given twice"
        );
        assert_eq!(
            error_of("size 0 3\n"),
            "line 1: map size must be from 1 to 1024, got 0"
        );
        assert_eq!(
            error_of("\nsize 3 1025\n"),
            "line 2: map size must be from 1 to 1024, got 1025"
        );
        assert_eq!(
            error_of("size -2 3\n"),
            "line 1: '-2' is not a whole number from 0 up"
        );
    }

    #[test]
    fn picture_shape_errors() {
        assert_eq!(
            error_of("size 3 2\ncells\n...\n..\n"),
            "line 4: a row of 'cells' must have 3 symbols, found 2"
        );
        assert_eq!(
            error_of("size 3 2\ncells\n....\n...\n"),
            "line 3: a row of 'cells' must have 3 symbols, found 4"
        );
        assert_eq!(
            error_of("size 3 2\ncells\n...\n"),
            "'cells' needs 2 rows, but the file ends after 1"
        );
        // Пустая строка внутри рисунка это строка не той длины.
        assert_eq!(
            error_of("size 3 2\ncells\n...\n\n...\n"),
            "line 4: a row of 'cells' must have 3 symbols, found 0"
        );
        // Лишняя строка рисунка читается уже как обычная запись.
        assert_eq!(
            error_of("size 3 1\ncells\n...\n...\n"),
            "line 4: unknown record '...'"
        );
        assert_eq!(
            error_of("size 2 1\ncells\n..\nheights\n000\n"),
            "line 5: a row of 'heights' must have 2 symbols, found 3"
        );
    }

    #[test]
    fn unknown_symbol_errors() {
        assert_eq!(
            error_of("size 3 2\ncells\n...\n.x.\n"),
            "line 4: unknown symbol 'x' in 'cells', expected '.', '#', '=' or '*'"
        );
        assert_eq!(
            error_of("size 3 1\ncells\n...\nheights\n0a0\n"),
            "line 5: unknown symbol 'a' in 'heights', expected a digit"
        );
        // Нелатинская буква занимает два байта, но это один символ.
        assert_eq!(
            error_of("size 3 1\ncells\n.ж.\n"),
            "line 3: unknown symbol 'ж' in 'cells', expected '.', '#', '=' or '*'"
        );
    }

    #[test]
    fn block_errors() {
        assert_eq!(error_of("size 2 1\n"), "map has no 'cells' block");
        assert_eq!(
            error_of("size 2 1\nheights\n00\n"),
            "map has no 'cells' block"
        );
        assert_eq!(
            error_of("size 2 1\ncells\n..\ncells\n..\n"),
            "line 4: 'cells' is given twice"
        );
        assert_eq!(
            error_of("size 2 1\ncells\n..\nheights\n00\nheights\n00\n"),
            "line 6: 'heights' is given twice"
        );
        assert_eq!(
            error_of("size 2 1\ncells now\n..\n"),
            "line 2: expected 'cells' alone"
        );
        assert_eq!(
            error_of("size 2 1\nwalls\n..\n"),
            "line 2: unknown record 'walls'"
        );
    }

    #[test]
    fn example_map_file_is_valid() {
        // `include_str!` вставляет текст файла в программу при сборке:
        // во время работы теста диск никто не читает.
        let map = map_of(include_str!("../../../maps/example.txt"));
        assert_eq!(map.size_x(), 16);
        assert_eq!(map.size_y(), 8);
        // Стена и проход в ней.
        assert!(!map.is_passable(cell(4, 5)));
        assert!(map.is_passable(cell(4, 3)));
        assert!(!map.is_passable(cell(4, 1)));
        // Вершина холма: три шага по полметра.
        assert_eq!(map.elevation(cell(11, 2)), Fixed::from_ratio(3, 2));
    }
}
