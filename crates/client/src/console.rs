//! Консоль: отладочное окно со строкой ввода и журналом ответов.
//!
//! Открывается и закрывается клавишей `` ` `` (под Esc). Строка по Enter
//! уходит в `console_command::run_line`: там разбор и выполнение, здесь
//! только состояние окна, клавиши и отрисовка. Окно рисует egui, как
//! инспектор (решение № 33).
//!
//! Стрелки вверх и вниз листают выполненные строки; правила истории
//! лежат в `console_history.rs`.
//!
//! Пока консоль открыта, клавиатура принадлежит ей. Буквы команды
//! (`s`, `p`, `w`, `a`, пробел) иначе двигали бы камеру, ставили паузу
//! и включали отладочные слои. Поэтому система `toggle_and_take_keys`
//! до всех систем кадра очищает `ButtonInput<KeyCode>`: остальные системы
//! клавиш видят, что ничего не нажато, и про консоль не знают. Самому
//! полю ввода это не мешает: egui читает сообщения клавиатуры,
//! а не `ButtonInput`. Мышь при открытой консоли работает как обычно.
//!
//! Тексты на английском (решение № 22).

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};

use crate::console_command::run_line;
use crate::console_history::{ConsoleHistory, newer, older, remember};
use crate::cursor::CursorGround;
use crate::scenario_run::ScenarioRun;
use crate::simulation::SimWorld;
use crate::terrain::GroundRect;

/// Сколько последних строк хранит журнал. Старые строки выбрасываются:
/// журнал это память на глаз, а не запись игры.
pub const MAX_LOG_LINES: usize = 50;

/// Символ, который печатает клавиша открытия консоли.
const TOGGLE_SYMBOL: char = '`';

/// Состояние консоли.
#[derive(Resource, Default)]
pub struct Console {
    /// Показано ли окно. Пока оно показано, игровые клавиши не работают.
    pub open: bool,
    /// Что набрано в строке ввода.
    pub input: String,
    /// Журнал: набранные строки (с `> ` в начале) и ответы на них.
    pub log: Vec<String>,
}

/// Дописывает строку в журнал и выбрасывает самые старые сверх предела.
pub fn push_log(console: &mut Console, line: String) {
    console.log.push(line);
    while console.log.len() > MAX_LOG_LINES {
        // `remove(0)` сдвигает весь список; на 50 строках это незаметно.
        console.log.remove(0);
    }
}

/// Выполняет набранную строку: забирает её из поля ввода, пишет в журнал
/// её саму и ответ. Возвращает, попали ли команды в очередь мира.
pub fn submit(
    console: &mut Console,
    world: &mut sim::world::World,
    cursor_point: Option<Vec3>,
    ground: &GroundRect,
) -> bool {
    // `take` забирает строку из поля и оставляет в нём пустую: поле
    // очищено, а строка теперь наша, без копирования.
    let line = std::mem::take(&mut console.input);
    let reply = run_line(&line, world, cursor_point, ground);
    push_log(console, format!("> {}", line.trim()));
    push_log(console, reply.text);
    reply.queued
}

/// Клавиша `` ` `` открывает и закрывает консоль; пока консоль открыта,
/// нажатия клавиш прячутся от остальных систем.
///
/// Работает в `PreUpdate` сразу после того, как Bevy заполнил
/// `ButtonInput<KeyCode>`, то есть раньше любой системы, читающей клавиши.
pub fn toggle_and_take_keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut console: ResMut<Console>) {
    if keys.just_pressed(KeyCode::Backquote) {
        console.open = !console.open;
    }
    if console.open {
        // Забывает и зажатые клавиши, и нажатые в этом кадре.
        keys.reset_all();
    }
}

/// Ставит курсор поля ввода в конец строки. Нужно после подстановки
/// строки из истории: egui помнит старое место курсора, и оно оказалось
/// бы посреди новой строки.
///
/// Место курсора лежит в состоянии поля, которое egui хранит у себя
/// по идентификатору виджета. Состояния нет, пока поле ни разу
/// не получало фокус: тогда и курсора нет, двигать нечего.
fn cursor_to_end(context: &egui::Context, field: egui::Id, text: &str) {
    let mut state = match egui::TextEdit::load_state(context, field) {
        Some(state) => state,
        None => return,
    };
    // Курсор egui считает в символах, а не в байтах.
    let end = egui::text::CCursor::new(text.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    egui::TextEdit::store_state(context, field, state);
}

/// Рисует окно консоли. Работает в расписании `EguiPrimaryContextPass`,
/// как `inspector::show`.
pub fn show(
    mut contexts: EguiContexts,
    mut console: ResMut<Console>,
    mut history: ResMut<ConsoleHistory>,
    mut sim_world: ResMut<SimWorld>,
    cursor_ground: Res<CursorGround>,
    ground: Res<GroundRect>,
    run: Option<ResMut<ScenarioRun>>,
) -> Result {
    if !console.open {
        return Ok(());
    }
    // `ResMut` это обёртка над ссылкой. Обычная ссылка на саму структуру
    // позволяет замыканию ниже взять журнал для чтения, а строку ввода
    // для записи одновременно: это разные поля.
    let console: &mut Console = &mut console;
    let history: &mut ConsoleHistory = &mut history;

    let context = contexts.ctx_mut()?;
    let mut entered = false;
    egui::Window::new("Console")
        .default_width(420.0)
        .resizable(false)
        .show(context, |ui| {
            // Журнал с прокруткой; новые строки внизу, и прокрутка
            // держится за низ.
            egui::ScrollArea::vertical()
                .max_height(200.0)
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &console.log {
                        ui.label(line.as_str());
                    }
                });

            // Стрелки забираются у egui до отрисовки поля: иначе поле
            // само приняло бы их за движение курсора. `consume_key`
            // отвечает, была ли клавиша нажата, и убирает нажатие
            // из ввода этого кадра.
            let up = ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
            let down = ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
            let mut recalled = false;
            if up && older(history, &mut console.input) {
                recalled = true;
            }
            if down && newer(history, &mut console.input) {
                recalled = true;
            }

            let response =
                ui.add(egui::TextEdit::singleline(&mut console.input).desired_width(f32::INFINITY));
            if recalled {
                cursor_to_end(ui.ctx(), response.id, &console.input);
            }
            // Однострочное поле по Enter само отдаёт фокус: так egui
            // сообщает, что ввод закончен.
            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                entered = true;
            }
            // Фокус всегда в поле: консоль открывают, чтобы печатать.
            response.request_focus();
        });

    // Клавиша открытия печатает свой символ; в командах его нет.
    console.input.retain(|symbol| symbol != TOGGLE_SYMBOL);

    if !entered {
        return Ok(());
    }
    remember(history, &console.input);
    let queued = submit(console, &mut sim_world.world, cursor_ground.point, &ground);
    if !queued {
        return Ok(());
    }
    // Прогон сценария с этого момента расходится с прогоном без окна,
    // как после приказа мышью (`orders.rs`).
    if let Some(mut run) = run {
        run.modified = true;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::Map;

    /// Приложение без окна: консоль и система клавиш.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Console>()
            .add_systems(Update, toggle_and_take_keys);
        app
    }

    /// Один кадр, в начале которого нажата клавиша. Потом состояние
    /// «нажата в этом кадре» снимается, как это делает Bevy.
    fn frame_with_new_press(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }

    fn is_open(app: &App) -> bool {
        app.world().resource::<Console>().open
    }

    fn is_pressed(app: &App, key: KeyCode) -> bool {
        app.world().resource::<ButtonInput<KeyCode>>().pressed(key)
    }

    #[test]
    fn console_starts_closed_and_the_key_toggles_it() {
        let mut app = test_app();
        app.update();
        assert!(!is_open(&app));

        frame_with_new_press(&mut app, KeyCode::Backquote);
        assert!(is_open(&app));

        // Кадр без нового нажатия ничего не меняет.
        app.update();
        assert!(is_open(&app));

        // Открытая консоль очистила клавиши, поэтому второе нажатие
        // снова новое.
        frame_with_new_press(&mut app, KeyCode::Backquote);
        assert!(!is_open(&app));
    }

    #[test]
    fn open_console_hides_keys_from_other_systems() {
        let mut app = test_app();
        frame_with_new_press(&mut app, KeyCode::Backquote);

        frame_with_new_press(&mut app, KeyCode::KeyW);
        assert!(!is_pressed(&app, KeyCode::KeyW));
        frame_with_new_press(&mut app, KeyCode::Space);
        assert!(!is_pressed(&app, KeyCode::Space));
    }

    #[test]
    fn closed_console_leaves_keys_alone() {
        let mut app = test_app();
        frame_with_new_press(&mut app, KeyCode::KeyW);
        assert!(is_pressed(&app, KeyCode::KeyW));

        // Открыли и закрыли: клавиши снова видны.
        frame_with_new_press(&mut app, KeyCode::Backquote);
        frame_with_new_press(&mut app, KeyCode::Backquote);
        frame_with_new_press(&mut app, KeyCode::KeyD);
        assert!(is_pressed(&app, KeyCode::KeyD));
    }

    #[test]
    fn log_keeps_only_the_last_lines() {
        let mut console = Console::default();
        for number in 0..(MAX_LOG_LINES + 7) {
            push_log(&mut console, format!("line {number}"));
        }
        assert_eq!(console.log.len(), MAX_LOG_LINES);
        assert_eq!(console.log[0], "line 7");
        assert_eq!(
            console.log[MAX_LOG_LINES - 1],
            format!("line {}", MAX_LOG_LINES + 6)
        );
    }

    /// Мир с ровной картой без юнитов и её прямоугольник.
    fn empty_world() -> (sim::world::World, GroundRect) {
        let map = Map::new(16, 16);
        let ground = crate::terrain::ground_rect(&map);
        (sim::world::World::new(1, map), ground)
    }

    #[test]
    fn submitted_line_and_its_reply_go_to_the_log() {
        let (mut world, ground) = empty_world();
        let mut console = Console {
            open: true,
            input: "  spawn vehicle 2 ".to_string(),
            log: Vec::new(),
        };
        let cursor = Some(Vec3::new(5.0, 0.0, -6.0));

        let queued = submit(&mut console, &mut world, cursor, &ground);

        assert!(queued);
        assert_eq!(console.input, "");
        assert_eq!(
            console.log,
            vec!["> spawn vehicle 2", "queued 2 vehicle at 5.00, 6.00"]
        );
        assert_eq!(world.commands.len(), 2);
    }

    #[test]
    fn bad_line_is_answered_and_queues_nothing() {
        let (mut world, ground) = empty_world();
        let mut console = Console {
            open: true,
            input: "foo".to_string(),
            log: Vec::new(),
        };

        let queued = submit(&mut console, &mut world, None, &ground);

        assert!(!queued);
        assert_eq!(
            console.log,
            vec!["> foo", "unknown command 'foo', try 'help'"]
        );
        assert!(world.commands.is_empty());
    }
}
