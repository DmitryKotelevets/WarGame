//! Клиент игры: окно, рендер, ввод, звук, интерфейс.
//!
//! Клиент только читает состояние симуляции и превращает события в эффекты.
//! Любое изменение мира идёт через команды.
//!
//! Этот файл только собирает приложение Bevy: какие плагины подключены
//! и какие системы в каком расписании работают. Сама логика лежит
//! в соседних модулях, чтобы весь состав клиента читался в одном месте.

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};
use std::process::ExitCode;

mod camera;
mod camera_orbit;
mod camera_pan;
mod cursor;
mod debug_draw;
mod ground_height;
mod inspector;
mod order_marker;
mod orders;
mod overlay;
mod scene;
mod selection;
mod selection_drag;
mod simulation;
mod terrain;
mod unit_view;

/// Название в заголовке окна. Название игры ещё не выбрано (открытый
/// вопрос в docs/decisions.md), поэтому пока рабочее. На английском,
/// как все тексты для игрока (решение № 22).
const GAME_TITLE: &str = "RTS (working title)";

fn main() -> ExitCode {
    // Карта читается до создания окна: без неё мира нет, и показывать
    // нечего. Ошибка печатается в поток ошибок, программа завершается
    // с кодом 1, как `tools`.
    let map = match simulation::load_map(simulation::MAP_PATH) {
        Ok(map) => map,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("the game must be started from the repository root");
            return ExitCode::from(1);
        }
    };
    // Размеры карты для камеры и приказов. Считаются до того, как карта
    // уйдёт во владение мира.
    let ground_rect = terrain::ground_rect(&map);
    let ground_top = ground_height::ground_top(&map);

    // Версия правил симуляции видна в заголовке: по ней сразу понятно,
    // с какими реплеями совместима запущенная сборка.
    let window_title = format!("{GAME_TITLE}, sim v{}", sim::SIM_VERSION);

    // DefaultPlugins это стандартный набор Bevy: окно, рендер, ввод, ассеты.
    // Меняем в нём только настройки главного окна.
    let window_plugin = WindowPlugin {
        primary_window: Some(Window {
            title: window_title,
            ..default()
        }),
        ..default()
    };

    // Частота расписания FixedUpdate. Bevy копит прошедшее время и запускает
    // FixedUpdate столько раз, сколько тиков в него поместилось: при 60
    // кадрах в секунду это один тик на два кадра. `f64::from` превращает
    // целое в дробное без потери точности.
    let tick_time = Time::<Fixed>::from_hz(f64::from(sim::TICKS_PER_SECOND));

    App::new()
        .add_plugins(DefaultPlugins.set(window_plugin))
        // Считает FPS и складывает в DiagnosticsStore. Сам ничего не рисует.
        .add_plugins(FrameTimeDiagnosticsPlugin::default())
        // Отладочные окна egui. Сам ничего не показывает: окна рисуют
        // системы в расписании `EguiPrimaryContextPass`.
        .add_plugins(EguiPlugin::default())
        .insert_resource(tick_time)
        .insert_resource(simulation::new_sim_world(map))
        .insert_resource(ground_rect)
        .insert_resource(ground_top)
        .init_resource::<cursor::CursorGround>()
        .init_resource::<selection::Selection>()
        .init_resource::<selection_drag::SelectionDrag>()
        .init_resource::<order_marker::OrderMarker>()
        .init_resource::<inspector::PointerOverUi>()
        .init_resource::<debug_draw::DebugDraw>()
        // Startup выполняется один раз перед первым кадром. `chain` у пары
        // систем камеры задаёт порядок: фокус переводится на центр карты
        // после того, как камера создана.
        .add_systems(
            Startup,
            (
                scene::setup,
                terrain::setup,
                (camera::setup, camera::look_at_map).chain(),
                overlay::setup,
                unit_view::setup,
                selection_drag::setup_box,
            ),
        )
        // FixedUpdate: с постоянной частотой тиков. Здесь идёт симуляция.
        // `chain` задаёт порядок: позиции для отрисовки запоминаются
        // строго после шага.
        .add_systems(
            FixedUpdate,
            (simulation::advance, unit_view::record_positions).chain(),
        )
        // Update: один раз на каждый кадр.
        .add_systems(Update, (simulation::controls, overlay::update_text))
        // Кольца выделения рисуются под кубами, поэтому после того,
        // как кубы встали на место этого кадра.
        .add_systems(
            Update,
            (unit_view::interpolate, selection::draw_rings).chain(),
        )
        // Отладочные слои: сетка и пути. Клавиши читаются перед
        // отрисовкой, чтобы слой появился в кадре нажатия. Порядок
        // относительно остальных систем не важен: слои только читают мир.
        .add_systems(
            Update,
            (
                debug_draw::toggle,
                debug_draw::draw_grid,
                debug_draw::draw_paths,
            )
                .chain(),
        )
        // Камера: сначала ввод меняет её состояние, потом `place` один
        // раз ставит её по этому состоянию. После этого ищется точка
        // под курсором: луч идёт уже из нового положения камеры.
        // Выделение мышью читает этот луч, а рамка на экране рисуется
        // по тому, что выделение мышью записало в этом же кадре.
        // Приказ читает точку на земле и выделение. Маркер приказа
        // рисуется сразу за приказом, в том же кадре, и только потом
        // стареет: в кадре клика он виден в полном размере.
        .add_systems(
            Update,
            (
                camera_pan::pan,
                camera_orbit::zoom_and_turn,
                camera::place,
                cursor::track,
                inspector::track_pointer_over_ui,
                selection_drag::select_with_mouse,
                selection_drag::show_box,
                orders::order_move,
                order_marker::draw,
                order_marker::age,
            )
                .chain(),
        )
        // Проход egui по главному окну: здесь рисуются отладочные окна.
        .add_systems(EguiPrimaryContextPass, inspector::show)
        .run();

    ExitCode::SUCCESS
}
