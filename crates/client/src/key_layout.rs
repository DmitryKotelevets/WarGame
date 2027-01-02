//! Список клавиш для страницы `Keyboard layout` в меню (`menu.rs`).
//!
//! ВНИМАНИЕ: это второе место, где записаны клавиши. Сами они живут
//! в системах ввода (`camera_pan.rs`, `camera_orbit.rs`, `orders.rs`,
//! `order_drag.rs`, `selection_drag.rs`, `stance_keys.rs`, `simulation.rs`, `debug_draw.rs`,
//! `console.rs`, `menu.rs`). Появилась или сменилась клавиша: поправь
//! и здесь. Одно место на всё появится вместе с переназначением (шаг 13.4).
//!
//! Буквы это места клавиш на раскладке QWERTY: Bevy различает клавиши
//! по месту, поэтому при русской раскладке они работают те же.
//!
//! Тексты на английском (решение № 22).

/// Одна строка списка.
pub struct KeyRow {
    /// Что нажать. Несколько равных способов идут через запятую.
    pub keys: &'static str,
    /// Что будет.
    pub action: &'static str,
}

/// Группа строк под общим заголовком.
pub struct KeyGroup {
    pub title: &'static str,
    pub rows: &'static [KeyRow],
}

/// Короткая запись строки: список ниже читается как таблица.
const fn row(keys: &'static str, action: &'static str) -> KeyRow {
    KeyRow { keys, action }
}

/// Все клавиши игры.
pub const KEY_GROUPS: &[KeyGroup] = &[
    KeyGroup {
        title: "Camera",
        rows: &[
            row("W A S D, arrows, screen edge", "move"),
            row("Q / E", "turn"),
            row("R / F, mouse wheel", "zoom in / out"),
        ],
    },
    KeyGroup {
        title: "Units",
        rows: &[
            row("Left click", "select a unit"),
            row("Left drag", "select your units in the box"),
            row("Right click on the ground", "move"),
            row("Right drag", "move and face that way"),
            row("Right click on an enemy", "attack it"),
            row("Ctrl + right click", "move and attack on the way"),
            row("H", "hold position on / off"),
            row("T", "hold fire on / off"),
            row("V", "aggressive on / off"),
        ],
    },
    KeyGroup {
        title: "Time",
        rows: &[
            row("Space", "pause"),
            row(".", "one tick while paused"),
            row("= / -", "faster / slower"),
        ],
    },
    KeyGroup {
        title: "Debug",
        rows: &[
            row("G", "cell grid"),
            row("P", "unit paths"),
            row("L", "target lines"),
            row("C", "weapon range and chase limit"),
            row("U", "unit state"),
            row("B", "armor sides and hits"),
            row("K", "cover of squads and of the cell under the cursor"),
            row("`", "console"),
        ],
    },
    KeyGroup {
        title: "Menu",
        rows: &[row("Esc", "open, back, close")],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_filled_and_no_key_is_listed_twice() {
        let mut seen: Vec<&str> = Vec::new();
        for group in KEY_GROUPS {
            assert!(!group.title.is_empty());
            assert!(!group.rows.is_empty(), "{}", group.title);
            for row in group.rows {
                assert!(!row.action.is_empty(), "{}", row.keys);
                // «Q / E» и «A, B» это несколько клавиш в одной строке.
                for key in row.keys.split([',', '/']) {
                    let key = key.trim();
                    assert!(!key.is_empty(), "{}", row.keys);
                    assert!(!seen.contains(&key), "{key} is listed twice");
                    seen.push(key);
                }
            }
        }
    }
}
