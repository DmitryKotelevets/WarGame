//! История команд консоли: стрелка вверх подставляет в поле ввода
//! предыдущую выполненную строку, стрелка вниз следующую.
//!
//! Здесь только состояние и правила, без окна и без egui: обычные функции,
//! которые проверяются тестами. Клавиши читает `console::show` и вызывает
//! `older`, `newer` и `remember`.
//!
//! Правила:
//!
//! - Запоминается каждая выполненная строка, в том числе с ошибкой:
//!   опечатку удобнее поправить, чем набирать строку заново.
//! - Пустая строка и повтор последней не запоминаются: иначе десять
//!   одинаковых `spawn` подряд пришлось бы пролистывать десять раз.
//! - То, что игрок набрал до первого нажатия вверх, не теряется: стрелка
//!   вниз после самой новой строки возвращает этот черновик.
//! - Правка строки из истории не сохраняется: при листании дальше она
//!   пропадает. Сама история не меняется.
//!
//! История живёт до закрытия игры: в файл клиент пока ничего не пишет.

use bevy::prelude::*;

/// Сколько последних строк хранит история.
pub const MAX_HISTORY_LINES: usize = 50;

/// История команд консоли.
#[derive(Resource, Default)]
pub struct ConsoleHistory {
    /// Выполненные строки, от старых к новым.
    pub lines: Vec<String>,
    /// Номер строки истории, которая сейчас показана в поле ввода.
    /// `None`: игрок набирает новую строку, история не листается.
    pub position: Option<usize>,
    /// Что было в поле ввода до первого нажатия вверх.
    pub draft: String,
}

/// Запоминает выполненную строку и прекращает листание.
pub fn remember(history: &mut ConsoleHistory, line: &str) {
    history.position = None;
    history.draft.clear();

    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let repeats_last = match history.lines.last() {
        Some(last) => last == line,
        None => false,
    };
    if repeats_last {
        return;
    }

    history.lines.push(line.to_string());
    while history.lines.len() > MAX_HISTORY_LINES {
        // `remove(0)` сдвигает весь список; на 50 строках это незаметно.
        history.lines.remove(0);
    }
}

/// Стрелка вверх: в поле ввода встаёт строка старше показанной.
/// Отвечает, изменилось ли поле.
pub fn older(history: &mut ConsoleHistory, input: &mut String) -> bool {
    if history.lines.is_empty() {
        return false;
    }
    let position = match history.position {
        // Первое нажатие: набранное уходит в черновик, показывается
        // самая новая строка. `take` забирает строку из поля без
        // копирования; поле ниже всё равно получит другую.
        None => {
            history.draft = std::mem::take(input);
            history.lines.len() - 1
        }
        // Старше уже некуда.
        Some(0) => return false,
        Some(position) => position - 1,
    };
    history.position = Some(position);
    // `clone`: строка остаётся в истории, поле получает копию.
    *input = history.lines[position].clone();
    true
}

/// Стрелка вниз: в поле ввода встаёт строка новее показанной, а после
/// самой новой возвращается черновик. Отвечает, изменилось ли поле.
pub fn newer(history: &mut ConsoleHistory, input: &mut String) -> bool {
    let position = match history.position {
        Some(position) => position,
        // История не листается: стрелка вниз ничего не значит.
        None => return false,
    };
    if position + 1 == history.lines.len() {
        history.position = None;
        *input = std::mem::take(&mut history.draft);
    } else {
        history.position = Some(position + 1);
        *input = history.lines[position + 1].clone();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// История с тремя выполненными строками.
    fn three_lines() -> ConsoleHistory {
        let mut history = ConsoleHistory::default();
        remember(&mut history, "spawn");
        remember(&mut history, "spawn vehicle 3");
        remember(&mut history, "help");
        history
    }

    #[test]
    fn empty_history_changes_nothing() {
        let mut history = ConsoleHistory::default();
        let mut input = "spa".to_string();

        assert!(!older(&mut history, &mut input));
        assert!(!newer(&mut history, &mut input));

        assert_eq!(input, "spa");
        assert_eq!(history.position, None);
    }

    #[test]
    fn up_walks_from_the_newest_line_to_the_oldest_and_stops() {
        let mut history = three_lines();
        let mut input = String::new();

        assert!(older(&mut history, &mut input));
        assert_eq!(input, "help");
        assert!(older(&mut history, &mut input));
        assert_eq!(input, "spawn vehicle 3");
        assert!(older(&mut history, &mut input));
        assert_eq!(input, "spawn");

        // Старше нет: поле не меняется.
        assert!(!older(&mut history, &mut input));
        assert_eq!(input, "spawn");
        assert_eq!(history.position, Some(0));
    }

    #[test]
    fn down_walks_back_and_returns_the_draft() {
        let mut history = three_lines();
        let mut input = "hel".to_string();
        older(&mut history, &mut input);
        older(&mut history, &mut input);
        assert_eq!(input, "spawn vehicle 3");

        assert!(newer(&mut history, &mut input));
        assert_eq!(input, "help");
        assert!(newer(&mut history, &mut input));
        assert_eq!(input, "hel");
        assert_eq!(history.position, None);

        // Листание кончилось: ещё одно нажатие вниз ничего не делает.
        assert!(!newer(&mut history, &mut input));
        assert_eq!(input, "hel");
    }

    #[test]
    fn edit_of_a_recalled_line_is_dropped_and_history_stays() {
        let mut history = three_lines();
        let mut input = String::new();
        older(&mut history, &mut input);
        // Игрок правит показанную строку и листает дальше.
        input.push_str(" me");
        older(&mut history, &mut input);
        newer(&mut history, &mut input);

        assert_eq!(input, "help");
        assert_eq!(history.lines, vec!["spawn", "spawn vehicle 3", "help"]);
    }

    #[test]
    fn remembered_line_is_the_first_one_up() {
        let mut history = three_lines();
        let mut input = "draft".to_string();
        older(&mut history, &mut input);
        older(&mut history, &mut input);

        // Строку из истории выполнили: листание начинается заново.
        remember(&mut history, "spawn 2");
        assert_eq!(history.position, None);
        assert_eq!(history.draft, "");

        let mut input = String::new();
        assert!(older(&mut history, &mut input));
        assert_eq!(input, "spawn 2");
        // И черновик теперь пустой, а не старый.
        assert!(newer(&mut history, &mut input));
        assert_eq!(input, "");
    }

    #[test]
    fn empty_lines_and_repeats_are_not_remembered() {
        let mut history = ConsoleHistory::default();
        remember(&mut history, "");
        remember(&mut history, "   ");
        assert!(history.lines.is_empty());

        remember(&mut history, "  spawn 5 ");
        remember(&mut history, "spawn 5");
        remember(&mut history, "help");
        // Повтор не последней строки записывается.
        remember(&mut history, "spawn 5");

        assert_eq!(history.lines, vec!["spawn 5", "help", "spawn 5"]);
    }

    #[test]
    fn empty_line_still_ends_the_walk() {
        let mut history = three_lines();
        let mut input = String::new();
        older(&mut history, &mut input);

        remember(&mut history, "");

        assert_eq!(history.position, None);
        assert_eq!(history.lines.len(), 3);
    }

    #[test]
    fn history_keeps_only_the_last_lines() {
        let mut history = ConsoleHistory::default();
        for number in 0..(MAX_HISTORY_LINES + 4) {
            remember(&mut history, &format!("spawn {number}"));
        }
        assert_eq!(history.lines.len(), MAX_HISTORY_LINES);
        assert_eq!(history.lines[0], "spawn 4");
        assert_eq!(
            history.lines[MAX_HISTORY_LINES - 1],
            format!("spawn {}", MAX_HISTORY_LINES + 3)
        );
    }
}
