//! Рисунок карты символами.
//!
//! Карту с юнитами проще всего показать человеку (и агенту) текстом:
//!
//! ```text
//! ....#...
//! .u..#.2.
//! ........
//! ```
//!
//! Символы клеток те же, что в файле карты (`map_text.rs`): `.` голая
//! земля, `#` высокая стена, `=` низкая стенка, `*` кусты. Верхняя строка это дальний
//! край карты (наибольший y), как в файле и на экране. Рисунок карты без
//! юнитов можно вставить в блок `cells` файла как есть.
//!
//! `x` это остов подбитой техники: клетка непроходима, но не стена
//! (`wreck.rs`). В файле карты такого символа нет.
//!
//! Юниты рисуются поверх клеток: `u` один юнит, цифра от `2` до `9`
//! несколько, `+` десять и больше. Символ юнита закрывает символ клетки,
//! даже `#`: юнит в стене это ошибка, и её должно быть видно.
//!
//! Функция только читает карту и юнитов и возвращает строку. Печатает
//! её `tools`, позже её же вызовет MCP-сервер.

use crate::map::{CellCoord, CellObject, Map};
use crate::unit_store::UnitStore;
use crate::wreck::Wreck;

/// Рисунок карты с юнитами. Каждый ряд клеток это строка с `\n` в конце.
///
/// Юниты вне карты на рисунок не попадают. Если такие есть, после рисунка
/// идёт строка `units outside the map: N`. Юниты, отмеченные на удаление,
/// рисуются как обычные: до конца шага они в мире есть.
pub fn map_picture(map: &Map, units: &UnitStore, wrecks: &[Wreck]) -> String {
    let size_x = map.size_x() as usize;
    let size_y = map.size_y() as usize;

    // Сколько юнитов стоит в каждой клетке. Клетки лежат рядами, как
    // в самой карте: номер клетки `y * size_x + x`.
    let mut units_in_cell: Vec<u32> = vec![0; size_x * size_y];
    let mut units_outside: u32 = 0;
    for unit in units.iter() {
        match map.cell_at(unit.position) {
            Some(cell) => {
                let index = cell.y as usize * size_x + cell.x as usize;
                units_in_cell[index] += 1;
            }
            None => units_outside += 1,
        }
    }

    let mut picture = String::new();
    // `.rev()` разворачивает обход: ряды идут от дальнего к ближнему,
    // потому что верхняя строка рисунка это наибольший y.
    for y in (0..map.size_y()).rev() {
        for x in 0..map.size_x() {
            let cell = CellCoord { x, y };
            let index = y as usize * size_x + x as usize;
            // Остов первым: он закрывает собой кусты.
            let has_wreck = !map.is_passable(cell) && wrecks.iter().any(|wreck| wreck.cell == cell);
            let ground = if has_wreck {
                'x'
            } else {
                match map.object(cell) {
                    CellObject::LowWall => '=',
                    CellObject::Bushes => '*',
                    CellObject::None if map.is_passable(cell) => '.',
                    CellObject::None => '#',
                }
            };
            picture.push(cell_symbol(ground, units_in_cell[index]));
        }
        picture.push('\n');
    }

    if units_outside > 0 {
        picture.push_str(&format!("units outside the map: {units_outside}\n"));
    }
    picture
}

/// Символ одной клетки: сама клетка (`ground`) или юниты поверх неё.
fn cell_symbol(ground: char, unit_count: u32) -> char {
    match unit_count {
        0 => ground,
        1 => 'u',
        2..=9 => {
            // Цифра как символ. `None` здесь невозможен: число от 2 до 9
            // это всегда одна десятичная цифра.
            match char::from_digit(unit_count, 10) {
                Some(digit) => digit,
                None => panic!("map_picture: {unit_count} is not a single digit"),
            }
        }
        // Десять и больше одной цифрой не записать.
        _ => '+',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::map_text::parse_map;
    use crate::vec2::Vec2Fixed;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Хранилище, в котором `count` юнитов стоят в одной точке.
    fn units_at(x: i32, y: i32, count: u32) -> UnitStore {
        let mut units = UnitStore::new();
        for _ in 0..count {
            units.spawn(Vec2Fixed::from_ints(x, y));
        }
        units
    }

    /// Карта из текста. Если разбор не удался, тест падает.
    fn map_of(text: &str) -> Map {
        match parse_map(text) {
            Ok(map) => map,
            Err(message) => panic!("карта должна разобраться, а получена ошибка: {message}"),
        }
    }

    #[test]
    fn flat_map_without_units() {
        let picture = map_picture(&Map::new(3, 2), &UnitStore::new(), &[]);
        assert_eq!(picture, "...\n...\n");
    }

    #[test]
    fn far_row_is_drawn_first() {
        let mut map = Map::new(3, 2);
        map.set_passable(cell(0, 1), false);
        assert_eq!(map_picture(&map, &UnitStore::new(), &[]), "#..\n...\n");

        let mut map = Map::new(3, 2);
        map.set_passable(cell(2, 0), false);
        assert_eq!(map_picture(&map, &UnitStore::new(), &[]), "...\n..#\n");
    }

    #[test]
    fn picture_repeats_the_cells_block_of_the_file() {
        let cells = "........\n..##....\n........\n";
        let map = map_of(&format!(
            "size 8 3\ncells\n{cells}heights\n00000000\n00120000\n00000000\n"
        ));
        assert_eq!(map_picture(&map, &UnitStore::new(), &[]), cells);
    }

    #[test]
    fn picture_of_the_example_map_can_be_parsed_back() {
        let map = map_of(include_str!("../../../maps/example.txt"));
        let picture = map_picture(&map, &UnitStore::new(), &[]);
        assert_eq!(picture.lines().count(), 8);

        // Рисунок годится как блок `cells`: проходимость после разбора
        // та же. Высоты в рисунке нет, поэтому сравниваем по клеткам.
        let again = map_of(&format!("size 16 8\ncells\n{picture}"));
        for y in 0..8 {
            for x in 0..16 {
                assert_eq!(
                    again.is_passable(cell(x, y)),
                    map.is_passable(cell(x, y)),
                    "клетка ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn single_unit_is_drawn_in_its_cell() {
        // Клетка 2 на 2: точка (5, 1) лежит в клетке (2, 0).
        let picture = map_picture(&Map::new(3, 2), &units_at(5, 1, 1), &[]);
        assert_eq!(picture, "...\n..u\n");
    }

    #[test]
    fn unit_on_a_border_is_drawn_in_the_further_cell() {
        // Точка (2, 2) это общий угол четырёх клеток; она принадлежит
        // правой верхней из них, клетке (1, 1).
        let picture = map_picture(&Map::new(3, 2), &units_at(2, 2, 1), &[]);
        assert_eq!(picture, ".u.\n...\n");
    }

    #[test]
    fn several_units_in_one_cell_are_counted() {
        let map = Map::new(3, 2);
        assert_eq!(map_picture(&map, &units_at(1, 1, 2), &[]), "...\n2..\n");
        assert_eq!(map_picture(&map, &units_at(1, 1, 9), &[]), "...\n9..\n");
        assert_eq!(map_picture(&map, &units_at(1, 1, 10), &[]), "...\n+..\n");
        assert_eq!(map_picture(&map, &units_at(1, 1, 12), &[]), "...\n+..\n");
    }

    #[test]
    fn units_in_different_cells_are_drawn_separately() {
        let mut units = units_at(1, 1, 2);
        units.spawn(Vec2Fixed::from_ints(5, 3));
        // Разные точки одной клетки считаются вместе.
        units.spawn(Vec2Fixed::new(
            Fixed::from_ratio(1, 2),
            Fixed::from_ratio(3, 2),
        ));
        assert_eq!(map_picture(&Map::new(3, 2), &units, &[]), "..u\n3..\n");
    }

    #[test]
    fn unit_hides_the_obstacle_under_it() {
        let mut map = Map::new(3, 2);
        map.set_passable(cell(0, 0), false);
        map.set_passable(cell(1, 0), false);
        assert_eq!(map_picture(&map, &units_at(1, 1, 1), &[]), "...\nu#.\n");
    }

    #[test]
    fn wreck_differs_from_a_wall_and_is_hidden_by_a_unit() {
        let mut map = Map::new(3, 2);
        for x in 0..3 {
            map.set_passable(cell(x, 0), false);
        }
        let mut wrecks = Vec::new();
        for x in 0..2 {
            wrecks.push(Wreck {
                cell: cell(x, 0),
                heading: Vec2Fixed::from_ints(1, 0),
                disappears_at: crate::tick::Tick::ZERO,
            });
        }
        let picture = map_picture(&map, &units_at(1, 1, 1), &wrecks);
        assert_eq!(picture, "...\nux#\n");
    }

    #[test]
    fn units_outside_the_map_are_counted_below_the_picture() {
        // Карта 3 на 2 клетки занимает x от 0 до 6 и y от 0 до 4.
        let mut units = units_at(-1, 1, 1);
        // Правый край карте не принадлежит.
        units.spawn(Vec2Fixed::from_ints(6, 1));
        units.spawn(Vec2Fixed::from_ints(3, 3));
        let picture = map_picture(&Map::new(3, 2), &units, &[]);
        assert_eq!(picture, ".u.\n...\nunits outside the map: 2\n");
    }

    #[test]
    fn unit_marked_for_removal_is_drawn_until_it_is_removed() {
        let map = Map::new(3, 2);
        let mut units = UnitStore::new();
        let id = units.spawn(Vec2Fixed::from_ints(1, 1));
        units.mark_for_removal(id);
        assert_eq!(map_picture(&map, &units, &[]), "...\nu..\n");

        units.remove_marked();
        assert_eq!(map_picture(&map, &units, &[]), "...\n...\n");
    }
}
