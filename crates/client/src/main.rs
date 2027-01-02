//! Клиент игры: окно, рендер, ввод, звук, интерфейс.
//!
//! Клиент только читает состояние симуляции и превращает события в эффекты.
//! Любое изменение мира идёт через команды.
//!
//! Запуск: `cargo run -p client` это обычная игра, `cargo run -p client --
//! scenarios/vehicles.txt` это прогон сценария в окне (`scenario_run.rs`).
//!
//! Этот файл только собирает приложение Bevy: какие плагины подключены
//! и какие системы в каком расписании работают. Сама логика лежит
//! в соседних модулях, чтобы весь состав клиента читался в одном месте.

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};
use std::process::ExitCode;

mod armor_debug;
mod bot;
mod camera;
mod camera_orbit;
mod camera_pan;
mod combat_debug;
mod combat_view;
mod console;
mod console_command;
mod console_history;
mod cover_debug;
mod cursor;
mod data_file;
mod debug_draw;
mod ground_height;
mod inspector;
mod key_layout;
mod menu;
mod module_badges;
mod order_drag;
mod order_marker;
mod orders;
mod overlay;
mod player;
mod restart;
mod scenario_run;
mod scene;
mod selection;
mod selection_drag;
mod shell_view;
mod simulation;
mod soldier_view;
mod stance_keys;
mod terrain;
mod turret_view;
mod unit_pose;
mod unit_shapes;
mod unit_view;
mod wreck_view;

/// Название в заголовке окна. Название игры ещё не выбрано (открытый
/// вопрос в docs/decisions.md), поэтому пока рабочее. На английском,
/// как все тексты для игрока (решение № 22).
const GAME_TITLE: &str = "RTS (working title)";

/// С чего начинается игра: мир и, если запущен сценарий, его прогон.
struct Start {
    sim_world: simulation::SimWorld,
    /// Из чего мир построен: по этому его построит заново рестарт.
    start_point: restart::StartPoint,
    run: Option<scenario_run::ScenarioRun>,
    /// Файл параметров, за которым клиент следит. У прогона сценария его
    /// нет: параметры там образцовые.
    data_file: Option<data_file::DataFile>,
}

/// Обычная игра: карта клиента, параметры из файла, пять пехотинцев и шесть единиц техники.
fn start_game() -> Result<Start, String> {
    let map = simulation::load_map(simulation::MAP_PATH)?;
    let (data_file, game_data) = data_file::load(data_file::DATA_PATH)?;
    Ok(Start {
        // `clone`: карта мира дальше живёт своей жизнью, исходная остаётся.
        sim_world: simulation::new_sim_world(map.clone(), game_data),
        start_point: restart::StartPoint::Game { map },
        run: None,
        data_file: Some(data_file),
    })
}

/// Прогон сценария: его карта, его юниты и его приказы в очереди.
/// Мир строит та же функция, что у `tools run` и MCP-сервера.
fn start_scenario(path: &str) -> Result<Start, String> {
    // Пустой путь это текущая папка: пути в сценарии считаются от корня
    // репозитория, как в `tools`.
    let (scenario, map) = scenario_run::load(std::path::Path::new(""), path)?;
    let run = scenario_run::new_scenario_run(path, &scenario);
    let world = scenario::run::build_world(&scenario, map.clone());
    Ok(Start {
        sim_world: simulation::SimWorld { world },
        start_point: restart::StartPoint::Scenario { scenario, map },
        run: Some(run),
        data_file: None,
    })
}

fn main() -> ExitCode {
    // Первый аргумент это имя самой программы, дальше то, что набрал
    // пользователь: ничего или файл сценария.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenario_path = match scenario_run::scenario_path_from_args(&args) {
        Ok(scenario_path) => scenario_path,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };

    // Мир строится до создания окна: без него показывать нечего. Ошибка
    // печатается в поток ошибок, программа завершается с кодом 1, как
    // `tools`.
    let start = match scenario_path {
        Some(path) => start_scenario(&path),
        None => start_game(),
    };
    let start = match start {
        Ok(start) => start,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("the game must be started from the repository root");
            return ExitCode::from(1);
        }
    };
    // Размеры карты для камеры и приказов.
    let ground_rect = terrain::ground_rect(&start.sim_world.world.map);
    let ground_top = ground_height::ground_top(&start.sim_world.world.map);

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

    let mut app = App::new();
    // Ресурс прогона есть только при запуске со сценарием: системы берут
    // его как `Option` и без него работают как в обычной игре.
    if let Some(run) = start.run {
        app.insert_resource(run);
    }
    // Так же и файл параметров: он есть только в обычной игре.
    if let Some(data_file) = start.data_file {
        app.insert_resource(data_file);
    }

    app.add_plugins(DefaultPlugins.set(window_plugin))
        // Считает FPS и складывает в DiagnosticsStore. Сам ничего не рисует.
        .add_plugins(FrameTimeDiagnosticsPlugin::default())
        // Отладочные окна egui. Сам ничего не показывает: окна рисуют
        // системы в расписании `EguiPrimaryContextPass`.
        .add_plugins(EguiPlugin::default())
        .insert_resource(tick_time)
        .insert_resource(start.sim_world)
        .insert_resource(start.start_point)
        .insert_resource(ground_rect)
        .insert_resource(ground_top)
        .init_resource::<cursor::CursorGround>()
        .init_resource::<selection::Selection>()
        .init_resource::<selection_drag::SelectionDrag>()
        .init_resource::<order_marker::OrderMarker>()
        .init_resource::<order_drag::OrderDrag>()
        .init_resource::<inspector::PointerOverUi>()
        .init_resource::<debug_draw::DebugDraw>()
        .init_resource::<console::Console>()
        .init_resource::<menu::Menu>()
        .init_resource::<restart::RestartRequest>()
        .init_resource::<combat_view::CombatEffects>()
        .init_resource::<armor_debug::ArmorHits>()
        .init_resource::<console_history::ConsoleHistory>()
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
        // `chain` задаёт порядок: сначала приказы противника на этот тик,
        // потом шаг мира. После шага погибшие уходят
        // из выделения и с экрана, на месте техники встают остовы, юниты, появившиеся
        // на этом тике, получают формы, фигур в отрядах становится столько,
        // сколько живых, и только потом позы всех форм
        // запоминаются для отрисовки. События боя живут один тик, поэтому
        // собираются здесь же, а не раз в кадр.
        .add_systems(
            FixedUpdate,
            (
                bot::command_enemy,
                simulation::advance,
                combat_view::collect,
                armor_debug::collect,
                selection::forget_dead,
                unit_shapes::remove_dead,
                wreck_view::sync_wrecks,
                unit_shapes::add_new_units,
                soldier_view::sync_soldiers,
                unit_view::record_positions,
                turret_view::record_turrets,
            )
                .chain(),
        )
        // Update: один раз на каждый кадр.
        // Остановка сценария снимается после клавиш времени: в том же
        // кадре, где игрок снял паузу. Файл параметров проверяется перед
        // оверлеем: итог перезагрузки виден в том же кадре.
        .add_systems(
            Update,
            (
                simulation::controls,
                scenario_run::release_hold,
                data_file::watch,
                overlay::update_text,
            )
                .chain(),
        )
        // Бойцы встают вокруг своего отряда, а кольца выделения рисуются
        // под ним, поэтому и то и другое после того, как он встал на место
        // этого кадра.
        .add_systems(
            Update,
            (
                unit_view::interpolate,
                soldier_view::place_soldiers,
                selection::draw_rings,
            )
                .chain(),
        )
        // Башни стоят на корпусах сами, здесь только их поворот.
        .add_systems(Update, turret_view::interpolate_turrets)
        // Снаряды в полёте. Порядок не важен: мир только читается.
        .insert_gizmo_config(shell_view::ShellGizmos, shell_view::line_config())
        .add_systems(Update, shell_view::draw)
        // Линии винтовок и вспышки попаданий. Сначала рисуются, потом
        // стареют: каждый след виден хотя бы один кадр.
        .insert_gizmo_config(combat_view::FlashGizmos, combat_view::flash_config())
        .add_systems(Update, (combat_view::draw, combat_view::age).chain())
        // Отладочные слои: сетка, пути, линии целей и круги. Клавиши читаются перед
        // отрисовкой, чтобы слой появился в кадре нажатия. Порядок
        // относительно остальных систем не важен: слои только читают мир.
        .add_systems(
            Update,
            (
                debug_draw::toggle,
                debug_draw::draw_grid,
                debug_draw::draw_paths,
                combat_debug::draw_targets,
                combat_debug::draw_circles,
            )
                .chain(),
        )
        // Броня: кольцо стоит вокруг нарисованной машины, поэтому после того,
        // как формы встали на место этого кадра. Отметки сначала рисуются,
        // потом стареют.
        .add_systems(
            Update,
            (armor_debug::draw, armor_debug::age)
                .chain()
                .after(debug_draw::toggle)
                .after(unit_view::interpolate),
        )
        // Укрытие: кольца отрядов стоят вокруг нарисованных форм, а кольцо
        // клетки под курсором ждёт луч этого кадра.
        .insert_gizmo_config(cover_debug::CoverGizmos, cover_debug::line_config())
        .add_systems(
            Update,
            cover_debug::draw
                .after(debug_draw::toggle)
                .after(unit_view::interpolate)
                .after(cursor::track),
        )
        // Камера: сначала ввод меняет её состояние, потом `place` один
        // раз ставит её по этому состоянию. После этого ищется точка
        // под курсором: луч идёт уже из нового положения камеры.
        // Выделение мышью читает этот луч, а рамка на экране рисуется
        // по тому, что выделение мышью записало в этом же кадре.
        // Приказ читает точку на земле и выделение. Нажатие правой кнопки
        // разбирает `give_orders`, отпускание `finish`. Маркер приказа
        // рисуется после них, в том же кадре, и только потом
        // стареет: в кадре приказа он виден в полном размере.
        // Пока открыто меню, ввод камеры, выделение и приказы не работают
        // (`run_if`), а остальное рисуется как обычно.
        .add_systems(
            Update,
            (
                camera_pan::pan.run_if(menu::is_closed),
                camera_orbit::zoom_and_turn.run_if(menu::is_closed),
                camera::place,
                cursor::track,
                inspector::track_pointer_over_ui,
                selection_drag::select_with_mouse.run_if(menu::is_closed),
                selection_drag::show_box,
                orders::give_orders.run_if(menu::is_closed),
                order_drag::finish.run_if(menu::is_closed),
                stance_keys::give_stance,
                order_drag::draw,
                order_marker::draw,
                order_marker::age,
            )
                .chain(),
        )
        // PreUpdate: до систем кадра. `InputSystems` это системы Bevy,
        // которые заполняют состояние клавиш; сразу после них консоль
        // читает свою клавишу и, пока открыта, прячет клавиши от всех
        // систем `Update` (`console.rs`). Меню делает то же и стоит первым:
        // открытое, оно прячет клавишу и от консоли (`menu.rs`).
        .add_systems(
            PreUpdate,
            (menu::toggle_and_take_keys, console::toggle_and_take_keys)
                .chain()
                .after(InputSystems),
        )
        // Рестарт из меню: до тиков кадра, поэтому они идут уже в новом мире.
        .add_systems(PreUpdate, restart::restart.run_if(restart::is_requested))
        // Проход egui по главному окну: здесь рисуются отладочные окна,
        // подписи и значки над юнитами и меню.
        .add_systems(
            EguiPrimaryContextPass,
            (
                combat_debug::draw_labels,
                module_badges::draw,
                inspector::show,
                console::show,
                menu::show,
            ),
        )
        .run();

    ExitCode::SUCCESS
}
