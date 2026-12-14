//! Сценарий прогона: с чего мир начинается и какие приказы получает.
//!
//! Сценарий это текстовый файл, по одной записи в строке:
//!
//! ```text
//! seed 2026             # сид мира, ровно один раз
//! ticks 10              # сколько шагов сделать, ровно один раз
//! map maps/example.txt  # файл карты, ровно один раз
//! unit 3 4              # юнит в точке (3, 4)
//! at 2 move 0 10 -20    # на тике 2 юнит номер 0 получает «иди в (10, -20)»
//! ```
//!
//! Всё после `#` это комментарий. Порядок строк не важен, кроме строк
//! `unit`: юниты получают номера 0, 1, 2... по порядку этих строк,
//! и приказы ссылаются на юнит по номеру.
//!
//! Путь в строке `map` считается от текущей папки, как и путь к самому
//! сценарию в аргументах программы: команды запускаются из корня
//! репозитория. Путь это одно слово, пробел и `#` в нём невозможны.
//! Карта обязательна: мира без карты не бывает, а запасная карта
//! по умолчанию спрятала бы забытую строку.
//!
//! Формат свой и разбирается вручную: пять видов строк не стоят
//! нового крейта. Координаты целые, дробные появятся, когда понадобятся.
//!
//! Этот модуль только читает текст: файл карты он не открывает, только
//! запоминает его имя. Карту читает `main.rs`, мир из сценария строит
//! `run.rs`.

use sim::tick::Tick;
use sim::vec2::Vec2Fixed;

/// Приказ «иди в точку» из строки `at`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScenarioMove {
    /// На каком тике приказ применяется.
    pub tick: Tick,
    /// Номер юнита по порядку строк `unit`. Это не `UnitId`: настоящие
    /// идентификаторы появятся, только когда `run.rs` создаст юнитов.
    pub unit: usize,
    pub target: Vec2Fixed,
}

/// Разобранный сценарий.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scenario {
    pub seed: u64,
    /// Сколько шагов сделать.
    pub ticks: u32,
    /// Путь к файлу карты, как он записан в строке `map`.
    pub map_path: String,
    /// Начальные позиции юнитов. Юниты создаются до первого шага.
    pub units: Vec<Vec2Fixed>,
    /// Приказы в порядке строк файла.
    pub moves: Vec<ScenarioMove>,
}

/// Разбирает текст сценария. Ошибка это готовое сообщение для человека
/// на английском, с номером строки, если ошибка в конкретной строке.
pub fn parse_scenario(text: &str) -> Result<Scenario, String> {
    // `None`, пока строка `seed`, `ticks` или `map` не встретилась: так видно
    // и отсутствие строки, и её повтор.
    let mut seed: Option<u64> = None;
    let mut ticks: Option<u32> = None;
    let mut map_path: Option<String> = None;
    let mut units = Vec::new();
    let mut moves = Vec::new();
    // Номера строк приказов, по одному на элемент `moves`. Нужны для
    // сообщения об ошибке в проверке после цикла.
    let mut move_lines = Vec::new();

    for (index, line) in text.lines().enumerate() {
        // Люди считают строки с единицы.
        let line_number = index + 1;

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
            "seed" => {
                if words.len() != 2 {
                    return Err(format!("line {line_number}: expected 'seed <number>'"));
                }
                if seed.is_some() {
                    return Err(format!("line {line_number}: 'seed' is given twice"));
                }
                seed = Some(parse_unsigned(words[1], line_number)?);
            }
            "ticks" => {
                if words.len() != 2 {
                    return Err(format!("line {line_number}: expected 'ticks <number>'"));
                }
                if ticks.is_some() {
                    return Err(format!("line {line_number}: 'ticks' is given twice"));
                }
                ticks = Some(parse_u32(words[1], line_number)?);
            }
            "map" => {
                if words.len() != 2 {
                    return Err(format!("line {line_number}: expected 'map <file>'"));
                }
                if map_path.is_some() {
                    return Err(format!("line {line_number}: 'map' is given twice"));
                }
                map_path = Some(words[1].to_string());
            }
            "unit" => {
                if words.len() != 3 {
                    return Err(format!("line {line_number}: expected 'unit <x> <y>'"));
                }
                let x = parse_coordinate(words[1], line_number)?;
                let y = parse_coordinate(words[2], line_number)?;
                units.push(Vec2Fixed::from_ints(x, y));
            }
            "at" => {
                if words.len() != 6 || words[2] != "move" {
                    return Err(format!(
                        "line {line_number}: expected 'at <tick> move <unit> <x> <y>'"
                    ));
                }
                let tick = parse_u32(words[1], line_number)?;
                let unit_number = parse_unsigned(words[3], line_number)?;
                let unit = match usize::try_from(unit_number) {
                    Ok(unit) => unit,
                    Err(_) => {
                        return Err(format!("line {line_number}: {unit_number} is too large"));
                    }
                };
                let x = parse_coordinate(words[4], line_number)?;
                let y = parse_coordinate(words[5], line_number)?;
                moves.push(ScenarioMove {
                    tick: Tick::from_raw(tick),
                    unit,
                    target: Vec2Fixed::from_ints(x, y),
                });
                move_lines.push(line_number);
            }
            unknown => {
                return Err(format!("line {line_number}: unknown record '{unknown}'"));
            }
        }
    }

    let seed = match seed {
        Some(seed) => seed,
        None => return Err("scenario has no 'seed' line".to_string()),
    };
    let ticks = match ticks {
        Some(ticks) => ticks,
        None => return Err("scenario has no 'ticks' line".to_string()),
    };
    let map_path = match map_path {
        Some(map_path) => map_path,
        None => return Err("scenario has no 'map' line".to_string()),
    };

    // Проверка идёт после цикла: приказ может стоять в файле раньше
    // строки `unit`, на которую он ссылается.
    for (scenario_move, line_number) in moves.iter().zip(&move_lines) {
        if scenario_move.unit >= units.len() {
            return Err(format!(
                "line {line_number}: move refers to unit {}, but the scenario has {} units",
                scenario_move.unit,
                units.len()
            ));
        }
    }

    Ok(Scenario {
        seed,
        ticks,
        map_path,
        units,
        moves,
    })
}

/// Целое число от нуля из одного слова.
fn parse_unsigned(word: &str, line_number: usize) -> Result<u64, String> {
    match word.parse::<u64>() {
        Ok(number) => Ok(number),
        Err(_) => Err(format!(
            "line {line_number}: '{word}' is not a whole number from 0 up"
        )),
    }
}

/// То же, но число должно поместиться в `u32`: так хранятся номера тиков.
fn parse_u32(word: &str, line_number: usize) -> Result<u32, String> {
    let number = parse_unsigned(word, line_number)?;
    match u32::try_from(number) {
        Ok(number) => Ok(number),
        Err(_) => Err(format!("line {line_number}: {number} is too large")),
    }
}

/// Координата: целое число со знаком.
fn parse_coordinate(word: &str, line_number: usize) -> Result<i32, String> {
    match word.parse::<i32>() {
        Ok(number) => Ok(number),
        Err(_) => Err(format!(
            "line {line_number}: '{word}' is not a whole coordinate"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ошибка разбора текста. Если разбор удался, тест падает.
    fn error_of(text: &str) -> String {
        match parse_scenario(text) {
            Ok(scenario) => panic!("сценарий должен быть отвергнут, а получен {scenario:?}"),
            Err(message) => message,
        }
    }

    #[test]
    fn full_scenario_is_parsed() {
        let text = "seed 2026\nticks 10\nmap maps/flat_64.txt\nunit 3 4\nunit -5 6\nat 2 move 0 10 -20\nat 100 move 1 -30 40\n";
        let scenario = parse_scenario(text).expect("сценарий правильный");
        assert_eq!(
            scenario,
            Scenario {
                seed: 2026,
                ticks: 10,
                map_path: "maps/flat_64.txt".to_string(),
                units: vec![Vec2Fixed::from_ints(3, 4), Vec2Fixed::from_ints(-5, 6)],
                moves: vec![
                    ScenarioMove {
                        tick: Tick::from_raw(2),
                        unit: 0,
                        target: Vec2Fixed::from_ints(10, -20),
                    },
                    ScenarioMove {
                        tick: Tick::from_raw(100),
                        unit: 1,
                        target: Vec2Fixed::from_ints(-30, 40),
                    },
                ],
            }
        );
    }

    #[test]
    fn comments_blank_lines_and_extra_spaces_are_ignored() {
        let plain =
            parse_scenario("seed 1\nticks 2\nmap a.txt\nunit 3 4\n").expect("сценарий правильный");
        let noisy = parse_scenario(
            "# заголовок\n\n   seed   1   # сид\n\t\nticks 2#без пробела\nmap a.txt\n  unit\t3  4\n   # конец",
        )
        .expect("сценарий правильный");
        assert_eq!(noisy, plain);
    }

    #[test]
    fn minimal_scenario_has_no_units_and_no_moves() {
        let scenario = parse_scenario("seed 0\nticks 0\nmap a.txt").expect("сценарий правильный");
        assert_eq!(scenario.seed, 0);
        assert_eq!(scenario.ticks, 0);
        assert!(scenario.units.is_empty());
        assert!(scenario.moves.is_empty());
    }

    #[test]
    fn the_largest_seed_is_accepted() {
        let scenario = parse_scenario("seed 18446744073709551615\nticks 1\nmap a.txt")
            .expect("сценарий правильный");
        assert_eq!(scenario.seed, u64::MAX);
    }

    #[test]
    fn line_order_does_not_matter() {
        // Приказ стоит раньше юнита, которому он отдан, а сид в конце.
        let scenario =
            parse_scenario("at 5 move 1 7 8\nunit 1 1\nticks 9\nunit 2 2\nmap a.txt\nseed 3\n")
                .expect("сценарий правильный");
        assert_eq!(scenario.seed, 3);
        assert_eq!(scenario.ticks, 9);
        // Номера юнитов идут по порядку строк `unit`.
        assert_eq!(
            scenario.units,
            vec![Vec2Fixed::from_ints(1, 1), Vec2Fixed::from_ints(2, 2)]
        );
        assert_eq!(scenario.moves.len(), 1);
        assert_eq!(scenario.moves[0].unit, 1);
    }

    #[test]
    fn unknown_record_is_an_error_with_its_line_number() {
        assert_eq!(
            error_of("seed 1\nticks 1\n\nspawn 1 2\n"),
            "line 4: unknown record 'spawn'"
        );
    }

    #[test]
    fn not_a_number_is_an_error() {
        assert_eq!(
            error_of("seed abc\nticks 1"),
            "line 1: 'abc' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of("seed 1\nticks 1\nunit 1.5 2"),
            "line 3: '1.5' is not a whole coordinate"
        );
    }

    #[test]
    fn negative_tick_is_an_error() {
        assert_eq!(
            error_of("seed 1\nticks 1\nunit 0 0\nat -2 move 0 1 1"),
            "line 4: '-2' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of("seed 1\nticks -1"),
            "line 2: '-1' is not a whole number from 0 up"
        );
    }

    #[test]
    fn tick_count_that_does_not_fit_is_an_error() {
        // 2^32: в `u32` не помещается.
        assert_eq!(
            error_of("seed 1\nticks 4294967296"),
            "line 2: 4294967296 is too large"
        );
    }

    #[test]
    fn wrong_number_of_fields_is_an_error() {
        assert_eq!(
            error_of("seed\nticks 1"),
            "line 1: expected 'seed <number>'"
        );
        assert_eq!(
            error_of("seed 1 2\nticks 1"),
            "line 1: expected 'seed <number>'"
        );
        assert_eq!(
            error_of("seed 1\nticks"),
            "line 2: expected 'ticks <number>'"
        );
        assert_eq!(
            error_of("seed 1\nticks 1\nunit 3"),
            "line 3: expected 'unit <x> <y>'"
        );
        assert_eq!(
            error_of("seed 1\nticks 1\nunit 0 0\nat 2 move 0 10"),
            "line 4: expected 'at <tick> move <unit> <x> <y>'"
        );
        // На месте `move` другое слово.
        assert_eq!(
            error_of("seed 1\nticks 1\nunit 0 0\nat 2 jump 0 10 10"),
            "line 4: expected 'at <tick> move <unit> <x> <y>'"
        );
    }

    #[test]
    fn missing_seed_or_ticks_is_an_error() {
        assert_eq!(error_of("ticks 1"), "scenario has no 'seed' line");
        assert_eq!(error_of("seed 1"), "scenario has no 'ticks' line");
        assert_eq!(error_of(""), "scenario has no 'seed' line");
    }

    #[test]
    fn repeated_seed_or_ticks_is_an_error() {
        assert_eq!(
            error_of("seed 1\nticks 1\nseed 1"),
            "line 3: 'seed' is given twice"
        );
        assert_eq!(
            error_of("ticks 1\nseed 1\n\nticks 2"),
            "line 4: 'ticks' is given twice"
        );
    }

    #[test]
    fn move_for_a_unit_that_does_not_exist_is_an_error() {
        assert_eq!(
            error_of("seed 1\nticks 1\nmap a.txt\nunit 0 0\nunit 1 1\nat 0 move 2 5 5"),
            "line 6: move refers to unit 2, but the scenario has 2 units"
        );
        assert_eq!(
            error_of("at 0 move 0 5 5\nseed 1\nticks 1\nmap a.txt"),
            "line 1: move refers to unit 0, but the scenario has 0 units"
        );
    }

    #[test]
    fn map_line_gives_the_path_as_written() {
        let scenario =
            parse_scenario("seed 1\nticks 1\nmap maps/example.txt\n").expect("сценарий правильный");
        assert_eq!(scenario.map_path, "maps/example.txt");
    }

    #[test]
    fn map_line_may_stand_anywhere_and_carry_a_comment() {
        let scenario = parse_scenario("  map   maps/a.txt#карта\nunit 1 1\nticks 1\nseed 1\n")
            .expect("сценарий правильный");
        assert_eq!(scenario.map_path, "maps/a.txt");
    }

    #[test]
    fn missing_map_is_an_error() {
        assert_eq!(error_of("seed 1\nticks 1\n"), "scenario has no 'map' line");
    }

    #[test]
    fn repeated_map_is_an_error() {
        // Даже одинаковая строка дважды это ошибка: как у `seed` и `ticks`.
        assert_eq!(
            error_of("seed 1\nticks 1\nmap a.txt\n\nmap a.txt\n"),
            "line 5: 'map' is given twice"
        );
    }

    #[test]
    fn map_line_needs_exactly_one_file() {
        assert_eq!(
            error_of("seed 1\nticks 1\nmap\n"),
            "line 3: expected 'map <file>'"
        );
        // Путь с пробелом это два слова.
        assert_eq!(
            error_of("seed 1\nmap my maps/a.txt\nticks 1\n"),
            "line 2: expected 'map <file>'"
        );
    }
}
