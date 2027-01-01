//! Сценарий прогона: с чего мир начинается и какие приказы получает.
//!
//! Сценарий это текстовый файл, по одной записи в строке:
//!
//! ```text
//! seed 2026             # сид мира, ровно один раз
//! ticks 10              # сколько шагов сделать, ровно один раз
//! map maps/example.txt  # файл карты, ровно один раз
//! armor                 # техника с бронёй, не больше одного раза
//! squads                # пехота отрядами по пять, не больше одного раза
//! unit 3 4              # юнит в точке (3, 4), пехотинец
//! unit 8 4 vehicle      # техника в точке (8, 4)
//! unit 9 4 vehicle second # то же, но второй стороны
//! at 2 move 0 10 -20    # на тике 2 юнит номер 0 получает «иди в (10, -20)»
//! at 5 group 40 30 0 2-4 # на тике 5 юниты 0, 2, 3, 4 получают один
//!                        # групповой приказ «идите в (40, 30)»
//! at 6 attack 4 0-2       # юниты 0, 1, 2 получают «атакуйте юнита 4»
//! at 6 attack_move 40 30 0-2 # они же: «идите с атакой в (40, 30)»
//! at 6 stance hold_position 0-2 # они же: держать позицию
//! at 6 face 0 1 0-2       # они же: стоять лицом вдоль +y
//! at 7 spawn 20 30 vehicle # на тике 7 в точке (20, 30) создаётся техника
//! ```
//!
//! Строка `armor` чисел не несёт: она включает второй набор образцовых
//! параметров (`GameData::reference_with_armor`). Без неё брони нет,
//! так читаются сценарии, написанные до её появления.
//!
//! Строка `squads` так же включает настоящие отряды
//! (`GameData::use_squads`). Без неё пехотинец это отряд из одного. Строки
//! друг от друга не зависят, можно написать обе.
//!
//! В строке `group` точка стоит перед списком юнитов, потому что список
//! переменной длины. Юниты перечисляются номерами через пробел; несколько
//! подряд можно записать диапазоном `A-B`, оба конца входят. Хотя бы один
//! юнит нужен. Повторы не запрещены: их пропускает сама симуляция.
//! Так же записан список в `attack`, `attack_move`, `stance` и `face`. Атаковать своего
//! не ошибка сценария: такой приказ симуляция пропустит.
//!
//! Режимов в строке `stance` четыре: `defensive`, `aggressive`,
//! `hold_position` и `hold_fire` (`sim::stance`).
//!
//! Два числа в строке `face` это направление, а не точка: `0 1` значит
//! «вдоль +y». Длина не важна, `0 0` это ошибка. Чтобы ехать с курсом,
//! строка `face` пишется после приказа ехать на том же тике: приказ ехать
//! прежний курс стирает (`sim::facing`).
//!
//! В строке `unit` после координат может стоять вид: `infantry`,
//! `vehicle` или `artillery`. Без слова юнит пехотинец: так читаются сценарии, написанные
//! до появления видов.
//!
//! После вида может стоять сторона: `first` или `second`. Без слова юнит
//! первой стороны, по той же причине. Сторона без вида не пишется: слово
//! после координат всегда вид.
//!
//! Строка `spawn` создаёт юнит по ходу прогона командой симуляции
//! (`sim::spawn`); вид и сторона необязательны, как в строке `unit`. Точка в стене
//! или вне карты не ошибка сценария: такую команду симуляция пропустит.
//! Номера такой юнит не получает, и приказать ему из сценария нельзя:
//! приказы называют только юнитов из строк `unit`.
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
//! Формат свой и разбирается вручную: двенадцать видов строк не стоят
//! нового крейта. Координаты целые, дробные появятся, когда понадобятся.
//!
//! Этот модуль только читает текст: файл карты он не открывает, только
//! запоминает его имя. Карту читает `files.rs`, мир из сценария строит
//! `run.rs`.

use sim::stance::Stance;
use sim::tick::Tick;
use sim::unit::{Side, UnitKind};
use sim::vec2::Vec2Fixed;

/// Юнит из строки `unit`: где стоит в начале, какого он вида и чей.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScenarioUnit {
    pub position: Vec2Fixed,
    pub kind: UnitKind,
    pub side: Side,
}

/// Приказ из строки `at`: когда и что.
///
/// `Copy` у приказа нет: в групповом приказе лежит список.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScenarioOrder {
    /// На каком тике приказ применяется.
    pub tick: Tick,
    pub action: ScenarioAction,
}

/// Что приказано. Юниты названы номерами по порядку строк `unit`. Это
/// не `UnitId`: настоящие идентификаторы появятся, только когда `run.rs`
/// создаст юнитов.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ScenarioAction {
    /// Строка `at <tick> move <unit> <x> <y>`: «иди в точку»,
    /// станет `Command::MoveTo`.
    Move { unit: usize, target: Vec2Fixed },
    /// Строка `at <tick> group <x> <y> <units...>`: «идите в точку» для
    /// группы, станет `Command::MoveGroup`. Юниты в порядке строки,
    /// диапазоны уже раскрыты.
    MoveGroup {
        units: Vec<usize>,
        target: Vec2Fixed,
    },
    /// Строка `at <tick> attack <target> <units...>`: «атакуйте юнита»,
    /// станет `Command::Attack`.
    Attack { units: Vec<usize>, target: usize },
    /// Строка `at <tick> attack_move <x> <y> <units...>`: «идите
    /// с атакой», станет `Command::AttackMove`.
    AttackMove {
        units: Vec<usize>,
        target: Vec2Fixed,
    },
    /// Строка `at <tick> stance <stance> <units...>`: «ведите себя так»,
    /// станет `Command::SetStance`.
    SetStance { units: Vec<usize>, stance: Stance },
    /// Строка `at <tick> face <x> <y> <units...>`: «стойте лицом туда»,
    /// станет `Command::Face`. Направление не нулевое.
    Face {
        units: Vec<usize>,
        direction: Vec2Fixed,
    },
    /// Строка `at <tick> spawn <x> <y> [infantry|vehicle|artillery [first|second]]`: «создать
    /// юнит», станет `Command::SpawnUnit`.
    Spawn {
        position: Vec2Fixed,
        kind: UnitKind,
        side: Side,
    },
}

/// Разобранный сценарий.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scenario {
    pub seed: u64,
    /// Сколько шагов сделать.
    pub ticks: u32,
    /// Путь к файлу карты, как он записан в строке `map`.
    pub map_path: String,
    /// Есть ли строка `armor`: у техники броня, у оружия пробитие
    /// (`GameData::reference_with_armor`).
    pub has_armor: bool,
    /// Есть ли строка `squads`: пехота это отряды по пять бойцов
    /// (`GameData::use_squads`).
    pub has_squads: bool,
    /// Юниты в порядке строк `unit`. Создаются до первого шага.
    pub units: Vec<ScenarioUnit>,
    /// Приказы в порядке строк файла. Список один на все виды приказов:
    /// приказы одного тика применяются в порядке постановки, и этот
    /// порядок часть прогона.
    pub orders: Vec<ScenarioOrder>,
}

/// Разбирает текст сценария. Ошибка это готовое сообщение для человека
/// на английском, с номером строки, если ошибка в конкретной строке.
pub fn parse_scenario(text: &str) -> Result<Scenario, String> {
    // `None`, пока строка `seed`, `ticks` или `map` не встретилась: так видно
    // и отсутствие строки, и её повтор.
    let mut seed: Option<u64> = None;
    let mut ticks: Option<u32> = None;
    let mut map_path: Option<String> = None;
    // Строка необязательна, и её отсутствие это ответ «брони нет».
    let mut has_armor = false;
    // Так же: без строки пехотинец один.
    let mut has_squads = false;
    let mut units = Vec::new();
    let mut orders = Vec::new();
    // Номера строк приказов, по одному на элемент `orders`. Нужны для
    // сообщения об ошибке в проверке после цикла.
    let mut order_lines = Vec::new();

    for (index, line) in text.lines().enumerate() {
        // Люди считают строки с единицы.
        let line_number = index + 1;

        let words = words_of(line);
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
            "armor" => {
                if words.len() != 1 {
                    return Err(format!(
                        "line {line_number}: expected 'armor' without values"
                    ));
                }
                if has_armor {
                    return Err(format!("line {line_number}: 'armor' is given twice"));
                }
                has_armor = true;
            }
            "squads" => {
                if words.len() != 1 {
                    return Err(format!(
                        "line {line_number}: expected 'squads' without values"
                    ));
                }
                if has_squads {
                    return Err(format!("line {line_number}: 'squads' is given twice"));
                }
                has_squads = true;
            }
            "unit" => {
                if words.len() < 3 || words.len() > 5 {
                    return Err(format!(
                        "line {line_number}: expected 'unit <x> <y> [infantry|vehicle|artillery [first|second]]'"
                    ));
                }
                let x = parse_coordinate(words[1], line_number)?;
                let y = parse_coordinate(words[2], line_number)?;
                let (kind, side) = parse_kind_and_side(&words[3..], line_number)?;
                units.push(ScenarioUnit {
                    position: Vec2Fixed::from_ints(x, y),
                    kind,
                    side,
                });
            }
            "at" => {
                orders.push(parse_order(&words, line_number)?);
                order_lines.push(line_number);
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
    for (order, line_number) in orders.iter().zip(&order_lines) {
        match &order.action {
            ScenarioAction::Move { unit, target: _ } => {
                check_unit_exists("move", *unit, units.len(), *line_number)?;
            }
            ScenarioAction::MoveGroup {
                units: group,
                target: _,
            } => {
                for unit in group {
                    check_unit_exists("group", *unit, units.len(), *line_number)?;
                }
            }
            ScenarioAction::Attack {
                units: group,
                target,
            } => {
                check_unit_exists("attack", *target, units.len(), *line_number)?;
                for unit in group {
                    check_unit_exists("attack", *unit, units.len(), *line_number)?;
                }
            }
            ScenarioAction::AttackMove {
                units: group,
                target: _,
            } => {
                for unit in group {
                    check_unit_exists("attack_move", *unit, units.len(), *line_number)?;
                }
            }
            ScenarioAction::SetStance {
                units: group,
                stance: _,
            } => {
                for unit in group {
                    check_unit_exists("stance", *unit, units.len(), *line_number)?;
                }
            }
            ScenarioAction::Face {
                units: group,
                direction: _,
            } => {
                for unit in group {
                    check_unit_exists("face", *unit, units.len(), *line_number)?;
                }
            }
            ScenarioAction::Spawn {
                position: _,
                kind: _,
                side: _,
            } => {
                // Команда создания ни на какой юнит не ссылается.
            }
        }
    }

    Ok(Scenario {
        seed,
        ticks,
        map_path,
        has_armor,
        has_squads,
        units,
        orders,
    })
}

/// Разбирает текст из одних приказов: те же строки `at`, что в сценарии,
/// без `seed`, `map` и `unit`. Так приказы посреди прогона отдаёт
/// MCP-сервер. Каждый приказ идёт с номером своей строки.
///
/// Есть ли юниты с такими номерами, здесь не проверяется: это знает
/// только тот, у кого мир.
pub fn parse_orders(text: &str) -> Result<Vec<(usize, ScenarioOrder)>, String> {
    let mut orders = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let words = words_of(line);
        if words.is_empty() {
            continue;
        }
        if words[0] != "at" {
            return Err(format!(
                "line {line_number}: expected an order starting with 'at', found '{}'",
                words[0]
            ));
        }
        orders.push((line_number, parse_order(&words, line_number)?));
    }
    Ok(orders)
}

/// Слова строки без комментария. Пустой список: в строке ничего нет.
fn words_of(line: &str) -> Vec<&str> {
    let content = match line.find('#') {
        Some(comment_start) => &line[..comment_start],
        None => line,
    };
    content.split_whitespace().collect()
}

/// Строка `at` любого вида, уже разбитая на слова. Вид это третье слово.
fn parse_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    // Третьего слова может не быть: такая строка попадает к `move`,
    // и он сообщает, чего не хватает.
    match words.get(2) {
        Some(&"group") => parse_group_order(words, line_number),
        Some(&"attack") => parse_attack_order(words, line_number),
        Some(&"attack_move") => parse_attack_move_order(words, line_number),
        Some(&"stance") => parse_stance_order(words, line_number),
        Some(&"face") => parse_face_order(words, line_number),
        Some(&"spawn") => parse_spawn_order(words, line_number),
        Some(_) | None => parse_move_order(words, line_number),
    }
}

/// Строка `at <tick> move <unit> <x> <y>`, уже разбитая на слова. Сюда же
/// попадает строка с незнакомым видом приказа: она получает ту же ошибку.
fn parse_move_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() != 6 || words[2] != "move" {
        return Err(format!(
            "line {line_number}: expected 'at <tick> move <unit> <x> <y>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let unit = parse_unit_number(words[3], line_number)?;
    let x = parse_coordinate(words[4], line_number)?;
    let y = parse_coordinate(words[5], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::Move {
            unit,
            target: Vec2Fixed::from_ints(x, y),
        },
    })
}

/// Строка `at <tick> group <x> <y> <units...>`, уже разбитая на слова.
/// Что номера юнитов существуют, проверяется позже, когда известны все
/// строки `unit`.
fn parse_group_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    // Пять слов до списка и хотя бы один юнит.
    if words.len() < 6 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> group <x> <y> <units...>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let x = parse_coordinate(words[3], line_number)?;
    let y = parse_coordinate(words[4], line_number)?;

    let units = parse_unit_list(&words[5..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::MoveGroup {
            units,
            target: Vec2Fixed::from_ints(x, y),
        },
    })
}

/// Строка `at <tick> attack <target> <units...>`, уже разбитая на слова.
fn parse_attack_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() < 5 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> attack <target> <units...>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let target = parse_unit_number(words[3], line_number)?;
    let units = parse_unit_list(&words[4..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::Attack { units, target },
    })
}

/// Строка `at <tick> attack_move <x> <y> <units...>`, уже разбитая
/// на слова.
fn parse_attack_move_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() < 6 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> attack_move <x> <y> <units...>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let x = parse_coordinate(words[3], line_number)?;
    let y = parse_coordinate(words[4], line_number)?;
    let units = parse_unit_list(&words[5..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::AttackMove {
            units,
            target: Vec2Fixed::from_ints(x, y),
        },
    })
}

/// Строка `at <tick> stance <stance> <units...>`, уже разбитая на слова.
fn parse_stance_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() < 5 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> stance <stance> <units...>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let stance = parse_stance(words[3], line_number)?;
    let units = parse_unit_list(&words[4..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::SetStance { units, stance },
    })
}

/// Строка `at <tick> face <x> <y> <units...>`, уже разбитая на слова.
fn parse_face_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() < 6 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> face <x> <y> <units...>'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let x = parse_coordinate(words[3], line_number)?;
    let y = parse_coordinate(words[4], line_number)?;
    // Симуляция такую команду молча пропустила бы, а в файле это опечатка.
    if x == 0 && y == 0 {
        return Err(format!("line {line_number}: 'face 0 0' has no direction"));
    }
    let units = parse_unit_list(&words[5..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::Face {
            units,
            direction: Vec2Fixed::from_ints(x, y),
        },
    })
}

/// Список юнитов приказа: номера и диапазоны `A-B`, уже раскрытые.
fn parse_unit_list(words: &[&str], line_number: usize) -> Result<Vec<usize>, String> {
    let mut units = Vec::new();
    for word in words {
        // `split_once` делит слово по первому дефису на две части;
        // `None`: дефиса нет, это один номер.
        match word.split_once('-') {
            None => units.push(parse_unit_number(word, line_number)?),
            Some((first_word, last_word)) => {
                let first = parse_unit_number(first_word, line_number)?;
                let last = parse_unit_number(last_word, line_number)?;
                if first > last {
                    return Err(format!(
                        "line {line_number}: unit range '{word}' goes backwards"
                    ));
                }
                // Диапазон с обоими концами: `1-3` это 1, 2, 3.
                for unit in first..=last {
                    units.push(unit);
                }
            }
        }
    }
    Ok(units)
}

/// Строка `at <tick> spawn <x> <y> [infantry|vehicle|artillery [first|second]]`, уже разбитая
/// на слова.
fn parse_spawn_order(words: &[&str], line_number: usize) -> Result<ScenarioOrder, String> {
    if words.len() < 5 || words.len() > 7 {
        return Err(format!(
            "line {line_number}: expected 'at <tick> spawn <x> <y> [infantry|vehicle|artillery [first|second]]'"
        ));
    }
    let tick = parse_u32(words[1], line_number)?;
    let x = parse_coordinate(words[3], line_number)?;
    let y = parse_coordinate(words[4], line_number)?;
    let (kind, side) = parse_kind_and_side(&words[5..], line_number)?;

    Ok(ScenarioOrder {
        tick: Tick::from_raw(tick),
        action: ScenarioAction::Spawn {
            position: Vec2Fixed::from_ints(x, y),
            kind,
            side,
        },
    })
}

/// Вид и сторона из слов после координат; `words` это ноль, одно или два
/// слова. Без слов юнит пехотинец первой стороны: это правило формата,
/// оно записано в начале файла, и по нему читаются сценарии, написанные
/// до появления видов и сторон.
fn parse_kind_and_side(words: &[&str], line_number: usize) -> Result<(UnitKind, Side), String> {
    let kind = match words.first() {
        Some(word) => parse_unit_kind(word, line_number)?,
        None => UnitKind::Infantry,
    };
    let side = match words.get(1) {
        Some(word) => parse_side(word, line_number)?,
        None => Side::First,
    };
    Ok((kind, side))
}

/// Сторона из одного слова. Слова те же, что печатает дамп мира
/// (`sim::world_dump::side_text`) и пишет реплей.
fn parse_side(word: &str, line_number: usize) -> Result<Side, String> {
    match word {
        "first" => Ok(Side::First),
        "second" => Ok(Side::Second),
        unknown => Err(format!(
            "line {line_number}: unknown side '{unknown}', expected 'first' or 'second'"
        )),
    }
}

/// Режим из одного слова. Слова те же, что печатает дамп мира
/// (`sim::world_dump::stance_text`) и пишет реплей.
fn parse_stance(word: &str, line_number: usize) -> Result<Stance, String> {
    match word {
        "defensive" => Ok(Stance::Defensive),
        "aggressive" => Ok(Stance::Aggressive),
        "hold_position" => Ok(Stance::HoldPosition),
        "hold_fire" => Ok(Stance::HoldFire),
        unknown => Err(format!(
            "line {line_number}: unknown stance '{unknown}', \
             expected 'defensive', 'aggressive', 'hold_position' or 'hold_fire'"
        )),
    }
}

/// Вид юнита из одного слова. Слова те же, что печатает дамп мира
/// (`sim::world_dump::kind_text`) и пишет реплей.
fn parse_unit_kind(word: &str, line_number: usize) -> Result<UnitKind, String> {
    match word {
        "infantry" => Ok(UnitKind::Infantry),
        "vehicle" => Ok(UnitKind::Vehicle),
        "artillery" => Ok(UnitKind::Artillery),
        unknown => Err(format!(
            "line {line_number}: unknown unit kind '{unknown}', \
             expected 'infantry', 'vehicle' or 'artillery'"
        )),
    }
}

/// Номер юнита из одного слова.
fn parse_unit_number(word: &str, line_number: usize) -> Result<usize, String> {
    let number = parse_unsigned(word, line_number)?;
    match usize::try_from(number) {
        Ok(number) => Ok(number),
        Err(_) => Err(format!("line {line_number}: {number} is too large")),
    }
}

/// Ошибка, если приказ вида `kind` (слово из строки `at`) называет юнит
/// с номером, которого в сценарии нет.
fn check_unit_exists(
    kind: &str,
    unit: usize,
    unit_count: usize,
    line_number: usize,
) -> Result<(), String> {
    if unit >= unit_count {
        return Err(format!(
            "line {line_number}: {kind} refers to unit {unit}, \
             but the scenario has {unit_count} units"
        ));
    }
    Ok(())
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
    /// Пехотинец в точке с целыми координатами.
    fn infantry(x: i32, y: i32) -> ScenarioUnit {
        ScenarioUnit {
            position: Vec2Fixed::from_ints(x, y),
            kind: UnitKind::Infantry,
            side: Side::First,
        }
    }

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
                has_armor: false,
                has_squads: false,
                units: vec![infantry(3, 4), infantry(-5, 6)],
                orders: vec![
                    ScenarioOrder {
                        tick: Tick::from_raw(2),
                        action: ScenarioAction::Move {
                            unit: 0,
                            target: Vec2Fixed::from_ints(10, -20),
                        },
                    },
                    ScenarioOrder {
                        tick: Tick::from_raw(100),
                        action: ScenarioAction::Move {
                            unit: 1,
                            target: Vec2Fixed::from_ints(-30, 40),
                        },
                    },
                ],
            }
        );
    }

    #[test]
    fn unit_kind_is_an_optional_third_word() {
        let scenario = parse_scenario(
            "seed 1\nticks 2\nmap a.txt\nunit 3 4\nunit 5 6 vehicle\nunit -7 8 infantry\n\
             unit 9 10 artillery\n",
        )
        .expect("сценарий правильный");
        // Без слова это пехота; номера по-прежнему по порядку строк.
        assert_eq!(
            scenario.units,
            vec![
                infantry(3, 4),
                ScenarioUnit {
                    position: Vec2Fixed::from_ints(5, 6),
                    kind: UnitKind::Vehicle,
                    side: Side::First,
                },
                infantry(-7, 8),
                ScenarioUnit {
                    position: Vec2Fixed::from_ints(9, 10),
                    kind: UnitKind::Artillery,
                    side: Side::First,
                },
            ]
        );
    }

    #[test]
    fn side_is_an_optional_word_after_the_kind() {
        let scenario = parse_scenario(
            "seed 1\nticks 9\nmap a.txt\nunit 1 1 vehicle\nunit 5 6 vehicle second\n\
             unit 7 8 infantry first\nat 2 spawn 3 4 infantry second\n",
        )
        .expect("сценарий правильный");
        let mut sides = Vec::new();
        for unit in &scenario.units {
            sides.push(unit.side);
        }
        assert_eq!(sides, vec![Side::First, Side::Second, Side::First]);
        assert_eq!(
            scenario.orders[0].action,
            ScenarioAction::Spawn {
                position: Vec2Fixed::from_ints(3, 4),
                kind: UnitKind::Infantry,
                side: Side::Second,
            }
        );
    }

    #[test]
    fn side_errors_name_the_line() {
        let head = "seed 1\nticks 1\n";
        // Сторона без вида: слово стоит на месте вида.
        assert_eq!(
            error_of(&format!("{head}unit 3 4 second")),
            "line 3: unknown unit kind 'second', expected 'infantry', 'vehicle' or 'artillery'"
        );
        assert_eq!(
            error_of(&format!("{head}unit 3 4 vehicle second 5")),
            "line 3: expected 'unit <x> <y> [infantry|vehicle|artillery [first|second]]'"
        );
        assert_eq!(
            error_of(&format!("{head}at 1 spawn 3 4 vehicle third")),
            "line 3: unknown side 'third', expected 'first' or 'second'"
        );
    }

    #[test]
    fn unit_kind_errors_name_the_line() {
        let head = "seed 1\nticks 1\n";
        assert_eq!(
            error_of(&format!("{head}unit 3 4 tank")),
            "line 3: unknown unit kind 'tank', expected 'infantry', 'vehicle' or 'artillery'"
        );
        // Слова вида пишутся строчными буквами, как и всё в сценарии.
        assert_eq!(
            error_of(&format!("{head}unit 3 4 Vehicle")),
            "line 3: unknown unit kind 'Vehicle', expected 'infantry', 'vehicle' or 'artillery'"
        );
        assert_eq!(
            error_of(&format!("{head}unit 3 4 vehicle 5")),
            "line 3: unknown side '5', expected 'first' or 'second'"
        );
        // Вид стоит после координат, а не перед ними.
        assert_eq!(
            error_of(&format!("{head}unit vehicle 3 4")),
            "line 3: 'vehicle' is not a whole coordinate"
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
        assert!(scenario.orders.is_empty());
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
        assert_eq!(scenario.units, vec![infantry(1, 1), infantry(2, 2)]);
        assert_eq!(
            scenario.orders,
            vec![ScenarioOrder {
                tick: Tick::from_raw(5),
                action: ScenarioAction::Move {
                    unit: 1,
                    target: Vec2Fixed::from_ints(7, 8),
                },
            }]
        );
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
            "line 3: expected 'unit <x> <y> [infantry|vehicle|artillery [first|second]]'"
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
    fn armor_line_turns_the_armor_on() {
        let with = parse_scenario("seed 1\narmor # броня\nticks 2\nmap a.txt\n");
        assert!(with.expect("сценарий правильный").has_armor);
        let without = parse_scenario("seed 1\nticks 2\nmap a.txt\n");
        assert!(!without.expect("сценарий правильный").has_armor);
    }

    #[test]
    fn armor_line_errors_name_the_line() {
        let head = "seed 1\nticks 2\nmap a.txt\n";
        assert_eq!(
            error_of(&format!("{head}armor\narmor\n")),
            "line 5: 'armor' is given twice"
        );
        assert_eq!(
            error_of(&format!("{head}armor 150 80 40\n")),
            "line 4: expected 'armor' without values"
        );
    }

    #[test]
    fn squads_line_turns_the_squads_on() {
        let with = parse_scenario("seed 1\nsquads # отряды\nticks 2\nmap a.txt\n")
            .expect("сценарий правильный");
        assert!(with.has_squads);
        // Строки независимы: отряды брони не включают.
        assert!(!with.has_armor);
        let without = parse_scenario("seed 1\narmor\nticks 2\nmap a.txt\n");
        assert!(!without.expect("сценарий правильный").has_squads);
    }

    #[test]
    fn squads_line_errors_name_the_line() {
        let head = "seed 1\nticks 2\nmap a.txt\n";
        assert_eq!(
            error_of(&format!("{head}squads\nsquads\n")),
            "line 5: 'squads' is given twice"
        );
        assert_eq!(
            error_of(&format!("{head}squads 5\n")),
            "line 4: expected 'squads' without values"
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

    /// Сценарий с пятью юнитами и строками приказов `orders`.
    fn with_five_units(orders: &str) -> String {
        format!(
            "seed 1\nticks 1\nmap a.txt\n\
             unit 0 0\nunit 3 0\nunit 6 0\nunit 9 0\nunit 12 0\n{orders}"
        )
    }

    /// Номера юнитов единственного группового приказа сценария.
    fn group_units(orders: &str) -> Vec<usize> {
        let scenario = parse_scenario(&with_five_units(orders)).expect("сценарий правильный");
        assert_eq!(scenario.orders.len(), 1);
        match &scenario.orders[0].action {
            ScenarioAction::MoveGroup { units, target: _ } => units.clone(),
            ScenarioAction::Move { .. } => panic!("ожидался групповой приказ"),
            ScenarioAction::Attack { .. } => panic!("ожидался групповой приказ"),
            ScenarioAction::AttackMove { .. } => panic!("ожидался групповой приказ"),
            ScenarioAction::SetStance { .. } => panic!("ожидался групповой приказ"),
            ScenarioAction::Face { .. } => panic!("ожидался групповой приказ"),
            ScenarioAction::Spawn { .. } => panic!("ожидался групповой приказ"),
        }
    }

    #[test]
    fn group_line_is_parsed() {
        let scenario = parse_scenario(&with_five_units("at 3 group 10 -20 0 2\n"))
            .expect("сценарий правильный");
        assert_eq!(
            scenario.orders,
            vec![ScenarioOrder {
                tick: Tick::from_raw(3),
                action: ScenarioAction::MoveGroup {
                    units: vec![0, 2],
                    target: Vec2Fixed::from_ints(10, -20),
                },
            }]
        );
    }

    #[test]
    fn unit_ranges_are_expanded_with_both_ends() {
        assert_eq!(group_units("at 0 group 5 5 1-3"), vec![1, 2, 3]);
        assert_eq!(group_units("at 0 group 5 5 0 2-4"), vec![0, 2, 3, 4]);
        assert_eq!(group_units("at 0 group 5 5 4 0-1 3"), vec![4, 0, 1, 3]);
        // Диапазон из одного юнита.
        assert_eq!(group_units("at 0 group 5 5 2-2"), vec![2]);
    }

    #[test]
    fn repeated_units_in_a_group_are_kept() {
        // Повторы пропускает сама симуляция; сценарий хранит строку
        // как есть.
        assert_eq!(group_units("at 0 group 5 5 1 1 0-1"), vec![1, 1, 0, 1]);
    }

    #[test]
    fn move_and_group_lines_keep_their_order() {
        let scenario = parse_scenario(&with_five_units(
            "at 4 move 0 1 1\nat 4 group 2 2 1-2\nat 4 move 3 3 3\n",
        ))
        .expect("сценарий правильный");

        let mut kinds = Vec::new();
        for order in &scenario.orders {
            match &order.action {
                ScenarioAction::Move { .. } => kinds.push("move"),
                ScenarioAction::MoveGroup { .. } => kinds.push("group"),
                ScenarioAction::Attack { .. } => kinds.push("attack"),
                ScenarioAction::AttackMove { .. } => kinds.push("attack_move"),
                ScenarioAction::SetStance { .. } => kinds.push("stance"),
                ScenarioAction::Face { .. } => kinds.push("face"),
                ScenarioAction::Spawn { .. } => kinds.push("spawn"),
            }
        }
        assert_eq!(kinds, vec!["move", "group", "move"]);
    }

    #[test]
    fn group_line_errors_name_the_line() {
        // Нет юнитов и нет точки: слов меньше, чем нужно.
        for line in ["at 0 group 5 5", "at 0 group 5", "at 0 group"] {
            assert_eq!(
                error_of(&with_five_units(line)),
                "line 9: expected 'at <tick> group <x> <y> <units...>'"
            );
        }
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 0 5")),
            "line 9: group refers to unit 5, but the scenario has 5 units"
        );
        // Юнит, которого нет, внутри диапазона.
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 3-6")),
            "line 9: group refers to unit 5, but the scenario has 5 units"
        );
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 4-2")),
            "line 9: unit range '4-2' goes backwards"
        );
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 a-3")),
            "line 9: 'a' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 3-")),
            "line 9: '' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of(&with_five_units("at 0 group 5 5 1-2-3")),
            "line 9: '2-3' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of(&with_five_units("at 0 group x 5 0")),
            "line 9: 'x' is not a whole coordinate"
        );
    }

    /// Единственный приказ сценария с тремя строками заголовка и строкой
    /// `line`.
    fn only_order(line: &str) -> ScenarioOrder {
        let text = format!("seed 1\nticks 9\nmap a.txt\n{line}\n");
        let scenario = parse_scenario(&text).expect("сценарий правильный");
        assert_eq!(scenario.orders.len(), 1);
        scenario.orders[0].clone()
    }

    #[test]
    fn attack_lines_are_parsed() {
        let order_of = |line: &str| {
            let scenario = parse_scenario(&with_five_units(line)).expect("сценарий правильный");
            assert_eq!(scenario.orders.len(), 1);
            scenario.orders[0].clone()
        };
        assert_eq!(
            order_of("at 6 attack 4 0-2"),
            ScenarioOrder {
                tick: Tick::from_raw(6),
                action: ScenarioAction::Attack {
                    units: vec![0, 1, 2],
                    target: 4,
                },
            }
        );
        assert_eq!(
            order_of("at 7 attack_move 40 -30 3 1"),
            ScenarioOrder {
                tick: Tick::from_raw(7),
                action: ScenarioAction::AttackMove {
                    units: vec![3, 1],
                    target: Vec2Fixed::from_ints(40, -30),
                },
            }
        );
    }

    #[test]
    fn attack_line_errors_name_the_line() {
        for (line, message) in [
            (
                "at 0 attack 4",
                "line 9: expected 'at <tick> attack <target> <units...>'",
            ),
            (
                "at 0 attack_move 5 5",
                "line 9: expected 'at <tick> attack_move <x> <y> <units...>'",
            ),
            (
                "at 0 attack 5 0",
                "line 9: attack refers to unit 5, but the scenario has 5 units",
            ),
            (
                "at 0 attack 0 4-5",
                "line 9: attack refers to unit 5, but the scenario has 5 units",
            ),
            (
                "at 0 attack_move 1 1 5",
                "line 9: attack_move refers to unit 5, but the scenario has 5 units",
            ),
        ] {
            assert_eq!(error_of(&with_five_units(line)), message);
        }
    }

    #[test]
    fn stance_lines_are_parsed() {
        for (word, stance) in [
            ("defensive", Stance::Defensive),
            ("aggressive", Stance::Aggressive),
            ("hold_position", Stance::HoldPosition),
            ("hold_fire", Stance::HoldFire),
        ] {
            let text = with_five_units(&format!("at 6 stance {word} 4 0-2"));
            let scenario = parse_scenario(&text).expect("сценарий правильный");
            assert_eq!(
                scenario.orders,
                vec![ScenarioOrder {
                    tick: Tick::from_raw(6),
                    action: ScenarioAction::SetStance {
                        units: vec![4, 0, 1, 2],
                        stance,
                    },
                }]
            );
        }
    }

    #[test]
    fn stance_line_errors_name_the_line() {
        for (line, message) in [
            (
                "at 0 stance hold_fire",
                "line 9: expected 'at <tick> stance <stance> <units...>'",
            ),
            (
                "at 0 stance hold 1",
                "line 9: unknown stance 'hold', \
                 expected 'defensive', 'aggressive', 'hold_position' or 'hold_fire'",
            ),
            (
                "at 0 stance hold_fire 4-5",
                "line 9: stance refers to unit 5, but the scenario has 5 units",
            ),
        ] {
            assert_eq!(error_of(&with_five_units(line)), message);
        }
    }

    #[test]
    fn face_line_is_parsed() {
        let scenario =
            parse_scenario(&with_five_units("at 6 face -3 4 4 0-2")).expect("сценарий правильный");
        assert_eq!(
            scenario.orders,
            vec![ScenarioOrder {
                tick: Tick::from_raw(6),
                action: ScenarioAction::Face {
                    units: vec![4, 0, 1, 2],
                    direction: Vec2Fixed::from_ints(-3, 4),
                },
            }]
        );
    }

    #[test]
    fn face_line_errors_name_the_line() {
        for (line, message) in [
            (
                "at 0 face 0 1",
                "line 9: expected 'at <tick> face <x> <y> <units...>'",
            ),
            ("at 0 face 0 0 1", "line 9: 'face 0 0' has no direction"),
            (
                "at 0 face north 1 1",
                "line 9: 'north' is not a whole coordinate",
            ),
            (
                "at 0 face 0 1 4-5",
                "line 9: face refers to unit 5, but the scenario has 5 units",
            ),
        ] {
            assert_eq!(error_of(&with_five_units(line)), message);
        }
    }

    #[test]
    fn spawn_line_is_parsed() {
        assert_eq!(
            only_order("at 5 spawn 10 20 vehicle"),
            ScenarioOrder {
                tick: Tick::from_raw(5),
                action: ScenarioAction::Spawn {
                    position: Vec2Fixed::from_ints(10, 20),
                    kind: UnitKind::Vehicle,
                    side: Side::First,
                },
            }
        );
        // Без слова это пехотинец, как в строке `unit`.
        assert_eq!(
            only_order("at 0 spawn -3 -4   # комментарий"),
            ScenarioOrder {
                tick: Tick::from_raw(0),
                action: ScenarioAction::Spawn {
                    position: Vec2Fixed::from_ints(-3, -4),
                    kind: UnitKind::Infantry,
                    side: Side::First,
                },
            }
        );
        assert_eq!(
            only_order("at 7 spawn 1 2 infantry").action,
            ScenarioAction::Spawn {
                position: Vec2Fixed::from_ints(1, 2),
                kind: UnitKind::Infantry,
                side: Side::First,
            }
        );
    }

    #[test]
    fn scenario_may_consist_of_spawn_lines_only() {
        let scenario =
            parse_scenario("seed 1\nticks 9\nmap a.txt\nat 0 spawn 1 1\nat 3 spawn 2 2\n")
                .expect("сценарий правильный");
        assert!(scenario.units.is_empty());
        assert_eq!(scenario.orders.len(), 2);
    }

    #[test]
    fn spawn_move_and_group_lines_keep_their_order() {
        let scenario = parse_scenario(&with_five_units(
            "at 4 move 0 1 1\nat 4 spawn 9 9 vehicle\nat 4 group 2 2 1 2\nat 4 spawn 8 8\n",
        ))
        .expect("сценарий правильный");
        let mut kinds = Vec::new();
        for order in &scenario.orders {
            kinds.push(match &order.action {
                ScenarioAction::Move { .. } => "move",
                ScenarioAction::MoveGroup { .. } => "group",
                ScenarioAction::Attack { .. } => "attack",
                ScenarioAction::AttackMove { .. } => "attack_move",
                ScenarioAction::SetStance { .. } => "stance",
                ScenarioAction::Face { .. } => "face",
                ScenarioAction::Spawn { .. } => "spawn",
            });
        }
        assert_eq!(kinds, vec!["move", "spawn", "group", "spawn"]);
    }

    #[test]
    fn spawn_line_errors_name_the_line() {
        let head = "seed 1\nticks 9\nmap a.txt\n";
        let expected = "line 4: expected 'at <tick> spawn <x> <y> [infantry|vehicle|artillery [first|second]]'";
        // Мало слов и много слов.
        assert_eq!(error_of(&format!("{head}at 1 spawn 5\n")), expected);
        assert_eq!(error_of(&format!("{head}at 1 spawn\n")), expected);
        assert_eq!(
            error_of(&format!("{head}at 1 spawn 5 6 vehicle first extra\n")),
            expected
        );
        assert_eq!(
            error_of(&format!("{head}at 1 spawn x 6\n")),
            "line 4: 'x' is not a whole coordinate"
        );
        assert_eq!(
            error_of(&format!("{head}at soon spawn 5 6\n")),
            "line 4: 'soon' is not a whole number from 0 up"
        );
        assert_eq!(
            error_of(&format!("{head}at 1 spawn 5 6 tank\n")),
            "line 4: unknown unit kind 'tank', expected 'infantry', 'vehicle' or 'artillery'"
        );
    }
}
