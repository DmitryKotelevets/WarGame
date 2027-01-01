//! Меню игры: `Esc` открывает его, а на странице клавиш возвращает назад.
//!
//! Пункты: список клавиш (`key_layout.rs`), продолжить, начать заново
//! (`restart.rs`), выйти. Внешний вид
//! временный: рисует egui, как отладочные окна (решение № 33). Чем рисовать
//! интерфейс игрока, решит веха 13, а настоящее главное меню это шаг 18.1.
//!
//! Пока меню открыто:
//! - Время стоит. Меню помнит, само ли его остановило: паузу, которую
//!   поставил игрок, закрытие меню не снимает.
//! - Клавиши видит только меню. Приём тот же, что у консоли: нажатия
//!   стираются в `PreUpdate`, до систем кадра.
//! - Мышью нельзя ни двигать камеру, ни выделять, ни приказывать:
//!   у этих систем в `main.rs` стоит условие `is_closed`.
//!
//! Консоль и меню вместе не открываются: у открытой консоли `Esc`
//! не работает, а открытое меню прячет от неё её клавишу.
//!
//! Тексты на английском (решение № 22).

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};

use crate::console::Console;
use crate::key_layout::KEY_GROUPS;
use crate::order_drag::OrderDrag;
use crate::restart::RestartRequest;
use crate::selection_drag::SelectionDrag;

/// Наименьшая ширина кнопок меню в логических пикселях.
const BUTTON_WIDTH: f32 = 200.0;

/// Сколько места по высоте окна оставить вокруг списка клавиш: на нём
/// стоят заголовок, кнопка и поля. Если список не влез, он листается.
const KEYS_MARGIN: f32 = 140.0;

/// Что сейчас показано.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MenuPage {
    #[default]
    Closed,
    /// Список пунктов.
    Main,
    /// Список клавиш.
    Keys,
}

/// Состояние меню.
#[derive(Resource, Default)]
pub struct Menu {
    pub page: MenuPage,
    /// Время остановило меню, а не игрок: при закрытии его надо пустить.
    stopped_time: bool,
}

/// Открывает меню и останавливает время, если оно шло.
fn open(menu: &mut Menu, time: &mut Time<Virtual>) {
    menu.page = MenuPage::Main;
    menu.stopped_time = !time.is_paused();
    time.pause();
}

/// Закрывает меню и пускает время, если его остановило меню.
fn close(menu: &mut Menu, time: &mut Time<Virtual>) {
    menu.page = MenuPage::Closed;
    if menu.stopped_time {
        time.unpause();
        menu.stopped_time = false;
    }
}

/// Условие для систем камеры и мыши: работают, только пока меню закрыто.
pub fn is_closed(menu: Res<Menu>) -> bool {
    menu.page == MenuPage::Closed
}

/// Клавиша `Esc`; пока меню открыто, нажатия прячутся от остальных систем.
///
/// Работает в `PreUpdate` перед такой же системой консоли.
pub fn toggle_and_take_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut menu: ResMut<Menu>,
    mut time: ResMut<Time<Virtual>>,
    mut drag: ResMut<SelectionDrag>,
    mut order_drag: ResMut<OrderDrag>,
    console: Res<Console>,
) {
    if keys.just_pressed(KeyCode::Escape) && !console.open {
        match menu.page {
            MenuPage::Closed => {
                open(&mut menu, &mut time);
                // Рамка и приказ, которые игрок тянул, отменяются: отпустить
                // кнопку он может уже по меню.
                drag.start = None;
                order_drag.active = None;
            }
            MenuPage::Main => close(&mut menu, &mut time),
            MenuPage::Keys => menu.page = MenuPage::Main,
        }
    }
    if menu.page == MenuPage::Closed {
        return;
    }

    let escape_is_held = keys.pressed(KeyCode::Escape);
    keys.reset_all();
    if escape_is_held {
        // Удерживаемую клавишу система присылает снова и снова. Если бы
        // `Esc` был забыт, каждый повтор считался бы новым нажатием,
        // и меню мигало бы. Поэтому он остаётся зажатым, но не «нажатым
        // в этом кадре».
        keys.press(KeyCode::Escape);
        keys.clear_just_pressed(KeyCode::Escape);
    }
}

/// Рисует меню. Работает в расписании `EguiPrimaryContextPass`, как окна
/// инспектора и консоли.
pub fn show(
    mut contexts: EguiContexts,
    mut menu: ResMut<Menu>,
    mut time: ResMut<Time<Virtual>>,
    mut restart: ResMut<RestartRequest>,
    mut exit: MessageWriter<AppExit>,
) -> Result {
    if menu.page == MenuPage::Closed {
        return Ok(());
    }
    let context = contexts.ctx_mut()?;
    // `Modal` это окно посередине экрана; всё под ним затемнено, и мышь
    // туда не доходит.
    egui::Modal::new(egui::Id::new("menu")).show(context, |ui| match menu.page {
        MenuPage::Closed => {}
        MenuPage::Main => {
            ui.vertical_centered_justified(|ui| {
                ui.set_width(BUTTON_WIDTH);
                ui.heading("Menu");
                if ui.button("Keyboard layout").clicked() {
                    menu.page = MenuPage::Keys;
                }
                if ui.button("Resume").clicked() {
                    close(&mut menu, &mut time);
                }
                if ui.button("Restart").clicked() {
                    // Сам рестарт пройдёт в начале следующего кадра.
                    restart.requested = true;
                    close(&mut menu, &mut time);
                }
                if ui.button("Quit").clicked() {
                    exit.write(AppExit::Success);
                }
            });
        }
        MenuPage::Keys => {
            ui.heading("Keyboard layout");
            let height = ui.ctx().content_rect().height() - KEYS_MARGIN;
            egui::ScrollArea::vertical()
                .max_height(height)
                .show(ui, show_keys);
            if ui.button("Back").clicked() {
                menu.page = MenuPage::Main;
            }
        }
    });
    Ok(())
}

/// Список клавиш: группы, в каждой два столбца.
fn show_keys(ui: &mut egui::Ui) {
    // Одна сетка на все группы: столбцы стоят ровно друг под другом.
    egui::Grid::new("keys").show(ui, |ui| {
        for group in KEY_GROUPS {
            ui.strong(group.title);
            ui.end_row();
            for row in group.rows {
                ui.monospace(row.keys);
                ui.label(row.action);
                ui.end_row();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Сколько раз сработала система мыши с условием `is_closed`.
    #[derive(Resource, Default)]
    struct MouseRuns(u32);

    fn count_run(mut runs: ResMut<MouseRuns>) {
        runs.0 += 1;
    }

    /// Приложение без окна: клавиши меню и консоли в том же порядке, что
    /// в игре, и система, которая работает только при закрытом меню.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Menu>()
            .init_resource::<Console>()
            .init_resource::<SelectionDrag>()
            .init_resource::<OrderDrag>()
            .init_resource::<MouseRuns>()
            .add_systems(
                PreUpdate,
                (toggle_and_take_keys, crate::console::toggle_and_take_keys).chain(),
            )
            .add_systems(Update, count_run.run_if(is_closed));
        app
    }

    /// Кадр, в начале которого пришло нажатие. Потом снимается только
    /// «нажата в этом кадре»: клавиша остаётся зажатой, как в Bevy.
    fn frame_with_press(app: &mut App, key: KeyCode) {
        let world = app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().press(key);
        app.update();
        let world = app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().clear();
    }

    /// Нажать и отпустить.
    fn tap(app: &mut App, key: KeyCode) {
        frame_with_press(app, key);
        let world = app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().release(key);
        world.resource_mut::<ButtonInput<KeyCode>>().clear();
    }

    fn page(app: &App) -> MenuPage {
        app.world().resource::<Menu>().page
    }

    fn time_is_stopped(app: &App) -> bool {
        app.world().resource::<Time<Virtual>>().is_paused()
    }

    #[test]
    fn escape_opens_goes_back_and_closes() {
        let mut app = test_app();
        app.update();
        assert_eq!(page(&app), MenuPage::Closed);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(page(&app), MenuPage::Main);

        app.world_mut().resource_mut::<Menu>().page = MenuPage::Keys;
        tap(&mut app, KeyCode::Escape);
        assert_eq!(page(&app), MenuPage::Main);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(page(&app), MenuPage::Closed);
    }

    #[test]
    fn repeated_presses_of_a_held_escape_do_nothing() {
        let mut app = test_app();
        // Клавиша не отпускается, а нажатия приходят снова.
        for _ in 0..4 {
            frame_with_press(&mut app, KeyCode::Escape);
            assert_eq!(page(&app), MenuPage::Main);
        }
    }

    #[test]
    fn menu_stops_the_time_and_starts_it_again() {
        let mut app = test_app();
        tap(&mut app, KeyCode::Escape);
        assert!(time_is_stopped(&app));
        // Страница клавиш время не пускает.
        app.world_mut().resource_mut::<Menu>().page = MenuPage::Keys;
        tap(&mut app, KeyCode::Escape);
        assert!(time_is_stopped(&app));
        tap(&mut app, KeyCode::Escape);
        assert!(!time_is_stopped(&app));
    }

    #[test]
    fn pause_set_by_the_player_outlives_the_menu() {
        let mut app = test_app();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        tap(&mut app, KeyCode::Escape);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(page(&app), MenuPage::Closed);
        assert!(time_is_stopped(&app));

        // И следующее открытие про прошлое не помнит.
        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        tap(&mut app, KeyCode::Escape);
        tap(&mut app, KeyCode::Escape);
        assert!(!time_is_stopped(&app));
    }

    #[test]
    fn open_menu_cancels_the_order_being_dragged() {
        let mut app = test_app();
        app.world_mut().resource_mut::<OrderDrag>().active =
            Some(crate::order_drag::tests::some_drag());
        tap(&mut app, KeyCode::Escape);
        assert!(app.world().resource::<OrderDrag>().active.is_none());
    }

    #[test]
    fn open_menu_takes_the_keys_and_the_mouse() {
        let mut app = test_app();
        app.world_mut().resource_mut::<SelectionDrag>().start = Some(Vec2::ZERO);
        tap(&mut app, KeyCode::Escape);
        // Начатая рамка отменена.
        assert_eq!(app.world().resource::<SelectionDrag>().start, None);

        frame_with_press(&mut app, KeyCode::KeyW);
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        assert!(!keys.pressed(KeyCode::KeyW));
        assert_eq!(app.world().resource::<MouseRuns>().0, 0);

        // Закрыли: всё снова работает.
        tap(&mut app, KeyCode::Escape);
        frame_with_press(&mut app, KeyCode::KeyD);
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        assert!(keys.pressed(KeyCode::KeyD));
        assert_eq!(app.world().resource::<MouseRuns>().0, 2);
    }

    #[test]
    fn menu_and_console_are_never_open_together() {
        let mut app = test_app();
        tap(&mut app, KeyCode::Escape);
        tap(&mut app, KeyCode::Backquote);
        assert!(!app.world().resource::<Console>().open);
        tap(&mut app, KeyCode::Escape);

        tap(&mut app, KeyCode::Backquote);
        assert!(app.world().resource::<Console>().open);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(page(&app), MenuPage::Closed);
        assert!(!time_is_stopped(&app));
    }
}
