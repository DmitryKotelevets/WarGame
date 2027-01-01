//! Команды консоли: разбор строки и её выполнение.
//!
//! Здесь нет ни окна, ни систем Bevy: только обычные функции, которые
//! проверяются тестами. Окно и клавиши лежат в `console.rs`.
//!
//! Команды:
//!
//! ```text
//! help
//! spawn [infantry|vehicle|artillery] [count] [enemy]
//! ```
//!
//! `spawn` создаёт юнитов в точке под курсором: игрок координат не знает,
//! а показать мышью быстрее. Вид по умолчанию пехота, как в сценарии;
//! число по умолчанию 1. Слово `enemy` в конце создаёт юнитов противника,
//! без него они игрока.
//!
//! Консоль сама мир не меняет. Она ставит `Command::SpawnUnit` в очередь,
//! как приказ мышью (`orders.rs`): юниты появятся на ближайшем тике,
//! и создание попадёт в хеш мира наравне с остальными командами.
//!
//! Все юниты одной команды ставятся в одну точку: разводит их симуляция
//! (`sim::collision`), куча вытягивается в линию вдоль оси x.
//!
//! Точку консоль проверяет сама, до постановки в очередь. Симуляция
//! команду в стену или мимо карты молча пропускает (`sim::spawn`),
//! и без проверки консоль ответила бы «поставлено», а юнит не появился бы.
//! Проверка та же, что в `sim::spawn::spawn_unit`: клетка есть и проходима.
//!
//! Тексты на английском (решение № 22).

use bevy::prelude::*;
use sim::command::Command;
use sim::unit::{Side, UnitKind};
use sim::world_dump::kind_text;

use crate::inspector::point_text;
use crate::orders::sim_point;
use crate::player::{ENEMY_SIDE, PLAYER_SIDE};
use crate::terrain::GroundRect;

/// Сколько юнитов самое большее создаёт одна команда. Все они встают
/// в одну точку, и большую кучу симуляция разводит долго.
pub const MAX_SPAWN_COUNT: u32 = 100;

/// Ответ на команду `help`.
const HELP_TEXT: &str =
    "commands: help | spawn [infantry|vehicle|artillery] [count] [enemy] (at the cursor)";

/// Разобранная строка консоли.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConsoleCommand {
    /// Показать список команд.
    Help,
    /// Создать `count` юнитов вида `kind` стороны `side` в точке
    /// под курсором.
    Spawn {
        kind: UnitKind,
        count: u32,
        side: Side,
    },
}

/// Что консоль отвечает на строку.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConsoleReply {
    /// Строка для журнала.
    pub text: String,
    /// Попали ли команды в очередь мира. По этому флагу прогон сценария
    /// отмечается изменённым.
    pub queued: bool,
}

/// Разбирает строку консоли. Ошибка это готовая строка для журнала.
pub fn parse_line(line: &str) -> Result<ConsoleCommand, String> {
    // `split_whitespace` режет строку по пробелам и выбрасывает пустые
    // куски: лишние пробелы в начале, в конце и между словами не мешают.
    let words: Vec<&str> = line.split_whitespace().collect();
    let name = match words.first() {
        Some(name) => *name,
        None => return Err("empty command, try 'help'".to_string()),
    };
    // Слова после имени команды.
    let arguments = &words[1..];

    match name {
        "help" => {
            if !arguments.is_empty() {
                return Err("'help' takes no arguments".to_string());
            }
            Ok(ConsoleCommand::Help)
        }
        "spawn" => parse_spawn(arguments),
        unknown => Err(format!("unknown command '{unknown}', try 'help'")),
    }
}

/// Разбирает слова после `spawn`: необязательный вид, потом необязательное
/// число, потом необязательное `enemy`.
fn parse_spawn(arguments: &[&str]) -> Result<ConsoleCommand, String> {
    let mut kind = UnitKind::Infantry;
    // `enemy` снимается с конца первым: дальше разбор прежний.
    // Образец `[before @ .., "enemy"]` значит «последнее слово `enemy`,
    // а всё до него назвать `before`».
    let (side, mut rest) = match arguments {
        [before @ .., "enemy"] => (ENEMY_SIDE, before),
        _ => (PLAYER_SIDE, arguments),
    };

    // Первое слово это вид, если оно не начинается с цифры. Иначе вида
    // нет, и слово это число.
    let first_is_kind = match rest.first() {
        Some(first) => !first.starts_with(|symbol: char| symbol.is_ascii_digit()),
        None => false,
    };
    if first_is_kind {
        kind = match rest[0] {
            "infantry" => UnitKind::Infantry,
            "vehicle" => UnitKind::Vehicle,
            "artillery" => UnitKind::Artillery,
            unknown => {
                return Err(format!(
                    "unknown unit kind '{unknown}', expected 'infantry', 'vehicle' or 'artillery'"
                ));
            }
        };
        rest = &rest[1..];
    }

    let count = match rest {
        [] => 1,
        [word] => match word.parse::<u32>() {
            Ok(count) => count,
            Err(_) => return Err(format!("count '{word}' is not a number")),
        },
        [_, extra, ..] => {
            return Err(format!(
                "unexpected word '{extra}', expected 'spawn [infantry|vehicle|artillery] [count] [enemy]'"
            ));
        }
    };
    if count == 0 || count > MAX_SPAWN_COUNT {
        return Err(format!("count must be from 1 to {MAX_SPAWN_COUNT}"));
    }

    Ok(ConsoleCommand::Spawn { kind, count, side })
}

/// Выполняет строку консоли и возвращает ответ для журнала.
///
/// `cursor_point` это точка земли под курсором (`CursorGround::point`),
/// `ground` это прямоугольник карты.
pub fn run_line(
    line: &str,
    world: &mut sim::world::World,
    cursor_point: Option<Vec3>,
    ground: &GroundRect,
) -> ConsoleReply {
    let command = match parse_line(line) {
        Ok(command) => command,
        Err(message) => {
            return ConsoleReply {
                text: message,
                queued: false,
            };
        }
    };

    match command {
        ConsoleCommand::Help => ConsoleReply {
            text: HELP_TEXT.to_string(),
            queued: false,
        },
        ConsoleCommand::Spawn { kind, count, side } => {
            run_spawn(kind, count, side, world, cursor_point, ground)
        }
    }
}

/// Ответ «создать здесь нельзя» с причиной.
fn cannot_spawn(reason: &str) -> ConsoleReply {
    ConsoleReply {
        text: format!("cannot spawn here: {reason}"),
        queued: false,
    }
}

/// Ставит в очередь `count` команд создания в точке под курсором.
fn run_spawn(
    kind: UnitKind,
    count: u32,
    side: Side,
    world: &mut sim::world::World,
    cursor_point: Option<Vec3>,
    ground: &GroundRect,
) -> ConsoleReply {
    let point = match cursor_point {
        Some(point) => point,
        None => return cannot_spawn("the cursor is not over the ground"),
    };
    // Та же граница, что у приказа мышью: луч у горизонта даёт точку
    // за километры от карты.
    if !crate::terrain::contains(ground, point) {
        return cannot_spawn("the cursor is outside the map");
    }
    let position = sim_point(point);
    let cell = match world.map.cell_at(position) {
        Some(cell) => cell,
        // Точка ровно на дальнем краю карты: в прямоугольник она входит,
        // а клетки под ней уже нет.
        None => return cannot_spawn("the cursor is outside the map"),
    };
    if !world.map.is_passable(cell) {
        return cannot_spawn("the cell is blocked");
    }

    // Команды на текущий тик: их применит ближайший `step()`. На паузе
    // они ждут в очереди, пока время не пойдёт.
    let tick = world.tick;
    for _ in 0..count {
        world.schedule_command(
            tick,
            Command::SpawnUnit {
                kind,
                side,
                position,
            },
        );
    }

    // Своих ответ не помечает: это обычный случай.
    let owner = if side == PLAYER_SIDE { "" } else { "enemy " };
    ConsoleReply {
        text: format!(
            "queued {count} {owner}{} at {}",
            kind_text(kind),
            point_text(position)
        ),
        queued: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{CellCoord, Map};
    use sim::tick::Tick;
    use sim::vec2::Vec2Fixed;

    /// Мир с ровной картой 32 на 32 клетки без юнитов и её прямоугольник.
    fn empty_world() -> (sim::world::World, GroundRect) {
        let map = Map::new(32, 32);
        let ground = crate::terrain::ground_rect(&map);
        (sim::world::World::new(1, map), ground)
    }

    /// Точка Bevy над точкой симуляции (x, y): решение № 31, y это -z.
    fn cursor_at(x: f32, y: f32) -> Option<Vec3> {
        Some(Vec3::new(x, 0.0, -y))
    }

    fn spawn(kind: UnitKind, count: u32) -> Result<ConsoleCommand, String> {
        Ok(ConsoleCommand::Spawn {
            kind,
            count,
            side: PLAYER_SIDE,
        })
    }

    #[test]
    fn spawn_line_is_parsed_with_defaults() {
        assert_eq!(parse_line("spawn"), spawn(UnitKind::Infantry, 1));
        assert_eq!(parse_line("spawn vehicle"), spawn(UnitKind::Vehicle, 1));
        assert_eq!(parse_line("spawn infantry"), spawn(UnitKind::Infantry, 1));
        assert_eq!(parse_line("spawn 5"), spawn(UnitKind::Infantry, 5));
        assert_eq!(parse_line("spawn vehicle 5"), spawn(UnitKind::Vehicle, 5));
        assert_eq!(parse_line("spawn 100"), spawn(UnitKind::Infantry, 100));
    }

    #[test]
    fn enemy_is_the_last_word_of_any_spawn_line() {
        for (line, kind, count) in [
            ("spawn enemy", UnitKind::Infantry, 1),
            ("spawn vehicle enemy", UnitKind::Vehicle, 1),
            ("spawn 5 enemy", UnitKind::Infantry, 5),
            ("spawn vehicle 3 enemy", UnitKind::Vehicle, 3),
            ("spawn artillery 2 enemy", UnitKind::Artillery, 2),
        ] {
            assert_eq!(
                parse_line(line),
                Ok(ConsoleCommand::Spawn {
                    kind,
                    count,
                    side: ENEMY_SIDE,
                }),
                "{line}"
            );
        }
        // Не в конце это не сторона, а непонятный вид.
        assert_eq!(
            parse_error("spawn enemy vehicle"),
            "unknown unit kind 'enemy', expected 'infantry', 'vehicle' or 'artillery'"
        );
    }

    #[test]
    fn spawned_enemies_belong_to_the_other_side() {
        let (mut world, ground) = empty_world();
        let reply = run_line(
            "spawn vehicle 3 enemy",
            &mut world,
            cursor_at(10.0, 20.0),
            &ground,
        );
        assert_eq!(reply.text, "queued 3 enemy vehicle at 10.00, 20.00");
        world.step();
        assert_eq!(world.units.len(), 3);
        for unit in world.units.iter() {
            assert_eq!(unit.side, ENEMY_SIDE);
        }
    }

    #[test]
    fn help_line_is_parsed() {
        assert_eq!(parse_line("help"), Ok(ConsoleCommand::Help));
    }

    #[test]
    fn extra_spaces_do_not_matter() {
        assert_eq!(
            parse_line("   spawn   vehicle    7  "),
            spawn(UnitKind::Vehicle, 7)
        );
        assert_eq!(parse_line(" help "), Ok(ConsoleCommand::Help));
    }

    /// Текст ошибки разбора строки; строка без ошибки это провал теста.
    fn parse_error(line: &str) -> String {
        match parse_line(line) {
            Ok(command) => panic!("строка '{line}' разобрана как {command:?}"),
            Err(message) => message,
        }
    }

    #[test]
    fn bad_lines_name_the_reason() {
        assert_eq!(parse_error(""), "empty command, try 'help'");
        assert_eq!(parse_error("   "), "empty command, try 'help'");
        assert_eq!(parse_error("foo"), "unknown command 'foo', try 'help'");
        assert_eq!(parse_error("help me"), "'help' takes no arguments");
        assert_eq!(
            parse_error("spawn tank"),
            "unknown unit kind 'tank', expected 'infantry', 'vehicle' or 'artillery'"
        );
        assert_eq!(
            parse_error("spawn vehicle many"),
            "count 'many' is not a number"
        );
        assert_eq!(parse_error("spawn 5x"), "count '5x' is not a number");
        assert_eq!(parse_error("spawn 0"), "count must be from 1 to 100");
        assert_eq!(parse_error("spawn 101"), "count must be from 1 to 100");
        assert_eq!(
            parse_error("spawn vehicle 5 6"),
            "unexpected word '6', expected 'spawn [infantry|vehicle|artillery] [count] [enemy]'"
        );
        // Вид после числа: порядок слов другой.
        assert_eq!(
            parse_error("spawn 5 vehicle"),
            "unexpected word 'vehicle', expected 'spawn [infantry|vehicle|artillery] [count] [enemy]'"
        );
        // Команды пишутся строчными буквами.
        assert_eq!(parse_error("Spawn"), "unknown command 'Spawn', try 'help'");
    }

    #[test]
    fn spawn_queues_commands_at_the_cursor_for_the_current_tick() {
        let (mut world, ground) = empty_world();
        // Мир не на нулевом тике: команда должна встать на текущий.
        world.step();
        world.step();

        let reply = run_line(
            "spawn vehicle 3",
            &mut world,
            cursor_at(10.5, 20.0),
            &ground,
        );

        assert_eq!(
            reply,
            ConsoleReply {
                text: "queued 3 vehicle at 10.50, 20.00".to_string(),
                queued: true,
            }
        );
        let scheduled = world.commands.scheduled();
        assert_eq!(scheduled.len(), 3);
        for entry in scheduled {
            assert_eq!(entry.tick, Tick::from_raw(2));
            assert_eq!(
                entry.command,
                Command::SpawnUnit {
                    kind: UnitKind::Vehicle,
                    side: PLAYER_SIDE,
                    position: Vec2Fixed::new(
                        sim::fixed::Fixed::from_ratio(21, 2),
                        sim::fixed::Fixed::from_int(20),
                    ),
                }
            );
        }

        // Ближайший шаг создаёт всех троих.
        world.step();
        assert_eq!(world.units.len(), 3);
        for unit in world.units.iter() {
            assert_eq!(unit.kind, UnitKind::Vehicle);
        }
        assert!(world.commands.is_empty());
    }

    #[test]
    fn spawn_without_words_creates_one_infantry_unit() {
        let (mut world, ground) = empty_world();
        let reply = run_line("spawn", &mut world, cursor_at(4.0, 4.0), &ground);
        assert_eq!(reply.text, "queued 1 infantry at 4.00, 4.00");
        world.step();
        assert_eq!(world.units.len(), 1);
        for unit in world.units.iter() {
            assert_eq!(unit.kind, UnitKind::Infantry);
        }
    }

    #[test]
    fn cursor_off_the_ground_queues_nothing() {
        let (mut world, ground) = empty_world();
        let reply = run_line("spawn 5", &mut world, None, &ground);
        assert_eq!(
            reply,
            ConsoleReply {
                text: "cannot spawn here: the cursor is not over the ground".to_string(),
                queued: false,
            }
        );
        assert!(world.commands.is_empty());
    }

    #[test]
    fn cursor_outside_the_map_queues_nothing() {
        let (mut world, ground) = empty_world();
        for cursor in [cursor_at(-3.0, 5.0), cursor_at(5.0, 500.0)] {
            let reply = run_line("spawn", &mut world, cursor, &ground);
            assert_eq!(
                reply.text,
                "cannot spawn here: the cursor is outside the map"
            );
            assert!(!reply.queued);
        }
        assert!(world.commands.is_empty());
    }

    #[test]
    fn blocked_cell_queues_nothing() {
        let (mut world, ground) = empty_world();
        world.map.set_passable(CellCoord { x: 3, y: 4 }, false);
        let centre = world.map.cell_center(CellCoord { x: 3, y: 4 });
        let cursor = cursor_at(
            crate::unit_view::fixed_to_f32(centre.x),
            crate::unit_view::fixed_to_f32(centre.y),
        );

        let reply = run_line("spawn vehicle 2", &mut world, cursor, &ground);

        assert_eq!(reply.text, "cannot spawn here: the cell is blocked");
        assert!(!reply.queued);
        assert!(world.commands.is_empty());
    }

    #[test]
    fn help_and_bad_lines_queue_nothing() {
        let (mut world, ground) = empty_world();

        let help = run_line("help", &mut world, cursor_at(4.0, 4.0), &ground);
        assert_eq!(help.text, HELP_TEXT);
        assert!(!help.queued);

        let bad = run_line("spawn tank", &mut world, cursor_at(4.0, 4.0), &ground);
        assert_eq!(
            bad.text,
            "unknown unit kind 'tank', expected 'infantry', 'vehicle' or 'artillery'"
        );
        assert!(!bad.queued);

        assert!(world.commands.is_empty());
    }

    /// За сколько тиков куча из `MAX_SPAWN_COUNT` юнитов обязана разойтись.
    const SPREAD_TICKS: u32 = 600;

    #[test]
    fn the_largest_spawn_spreads_out() {
        // Предел команды: сотня в одной точке посреди карты 64 на 64.
        let map = Map::new(64, 64);
        let ground = crate::terrain::ground_rect(&map);
        let mut world = sim::world::World::new(1, map);
        let line = format!("spawn vehicle {MAX_SPAWN_COUNT}");
        let reply = run_line(&line, &mut world, cursor_at(32.0, 32.0), &ground);
        assert!(reply.queued);

        for _ in 0..SPREAD_TICKS {
            world.step();
        }

        let units: Vec<&sim::unit::Unit> = world.units.iter().collect();
        assert_eq!(units.len(), MAX_SPAWN_COUNT as usize);
        for first in 0..units.len() {
            for second in (first + 1)..units.len() {
                let gap = (units[first].position - units[second].position).length();
                assert!(
                    gap >= units[first].radius + units[second].radius,
                    "юниты {first} и {second} наложены: расстояние {gap:?}"
                );
            }
        }
    }
}
