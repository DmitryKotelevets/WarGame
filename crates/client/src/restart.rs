//! Рестарт: начать заново ту же игру или тот же сценарий, не закрывая
//! окна. Просит о нём меню (`menu.rs`), выполняет система `restart`.
//!
//! Мир строят те же функции, что и при запуске программы, поэтому сценарий
//! после рестарта даёт тот же хеш. Карта и сценарий для этого лежат
//! в ресурсе `StartPoint` и заново из файлов не читаются: по карте уже
//! построены земля и границы камеры. Параметры берутся последние
//! исправные: за их файлом клиент следит и так (`data_file.rs`).
//!
//! ВНИМАНИЕ: всё, что клиент помнит о мире, должно сбрасываться здесь.
//! Номера юнитов нового мира те же, что у старого, поэтому забытая старая
//! запись не пропадёт сама, а достанется чужому юниту. Появился ресурс или
//! компонент, который помнит юнита, точку или тик мира: добавь его сюда.
//!
//! Камера, скорость, отладочные слои и консоль остаются как были: рестарт
//! нужен, чтобы посмотреть тот же бой ещё раз с того же места.

use bevy::prelude::*;
use scenario::parse::Scenario;
use sim::map::Map;

use crate::armor_debug::ArmorHits;
use crate::combat_view::CombatEffects;
use crate::data_file::{DataFile, DataStatus};
use crate::order_drag::OrderDrag;
use crate::order_marker::OrderMarker;
use crate::scenario_run::ScenarioRun;
use crate::selection::Selection;
use crate::simulation::{SimWorld, new_sim_world};
use crate::unit_shapes::{UnitShapes, spawn_shape};
use crate::unit_view::UnitView;
use crate::wreck_view::WreckView;

/// С чего игра началась. Не меняется, пока программа работает.
#[derive(Resource)]
pub enum StartPoint {
    /// Обычная игра: отряды на этой карте, параметры из `DataFile`.
    Game { map: Map },
    /// Прогон сценария на его карте, параметры образцовые.
    Scenario { scenario: Scenario, map: Map },
}

/// Просьба начать заново. Её ставит меню, снимает система `restart`.
#[derive(Resource, Default)]
pub struct RestartRequest {
    pub requested: bool,
}

/// Условие для системы `restart`: работает только в кадре рестарта.
pub fn is_requested(request: Res<RestartRequest>) -> bool {
    request.requested
}

/// Мир на нулевом тике. `data_file` есть только у обычной игры.
fn build_start_world(start: &StartPoint, data_file: Option<&DataFile>) -> SimWorld {
    match start {
        // `clone`: исходная карта нужна и следующему рестарту, а карту
        // мира меняют остовы.
        StartPoint::Game { map } => match data_file {
            Some(data_file) => new_sim_world(map.clone(), data_file.game_data.clone()),
            None => panic!("restart: the usual game has no data file"),
        },
        StartPoint::Scenario { scenario, map } => SimWorld {
            world: scenario::run::build_world(scenario, map.clone()),
        },
    }
}

/// Начинает заново. Работает в `PreUpdate`, то есть раньше тиков этого
/// кадра: они идут уже в новом мире, и старого с новыми формами никто
/// не увидит.
// Параметры системы Bevy это список того, что она меняет: здесь это ровно
// перечень сбрасываемого, и сокращать его незачем.
#[allow(clippy::too_many_arguments)]
pub fn restart(
    mut commands: Commands,
    mut request: ResMut<RestartRequest>,
    start: Res<StartPoint>,
    mut sim_world: ResMut<SimWorld>,
    data_file: Option<ResMut<DataFile>>,
    run: Option<ResMut<ScenarioRun>>,
    mut selection: ResMut<Selection>,
    mut effects: ResMut<CombatEffects>,
    mut armor_hits: ResMut<ArmorHits>,
    mut order_marker: ResMut<OrderMarker>,
    mut order_drag: ResMut<OrderDrag>,
    mut virtual_time: ResMut<Time<Virtual>>,
    mut fixed_time: ResMut<Time<Fixed>>,
    shapes: Res<UnitShapes>,
    unit_views: Query<Entity, With<UnitView>>,
    wreck_views: Query<Entity, With<WreckView>>,
) {
    request.requested = false;

    // `as_deref` превращает `Option<ResMut<..>>` в `Option<&..>`: функции
    // нужно только прочитать.
    *sim_world = build_start_world(&start, data_file.as_deref());
    if let Some(mut data_file) = data_file {
        match data_file.status {
            // Тик перезагрузки был в старом мире. Новый с этими числами
            // уже начался.
            DataStatus::Reloaded { .. } => data_file.status = DataStatus::Unchanged,
            // Файл всё ещё сломан, сообщение нужно.
            DataStatus::Broken { .. } | DataStatus::Unchanged => {}
        }
    }
    if let Some(mut run) = run {
        run.hold = false;
        run.modified = false;
    }

    selection.units.clear();
    *effects = CombatEffects::default();
    *armor_hits = ArmorHits::default();
    *order_marker = OrderMarker::default();
    *order_drag = OrderDrag::default();

    // Формы создаются здесь же, а не на ближайшем тике: иначе кадр
    // до него был бы пустым.
    // `chain` ставит второй обход следом за первым.
    for entity in unit_views.iter().chain(&wreck_views) {
        commands.entity(entity).despawn();
    }
    for unit in sim_world.world.units.iter() {
        spawn_shape(&mut commands, &shapes, &sim_world.world, unit);
    }

    // Время идёт, даже если до меню стояла пауза: на ней кончается любой
    // сценарий. Доля тика, накопленная старым миром, новому не нужна.
    virtual_time.unpause();
    let overstep = fixed_time.overstep();
    fixed_time.discard_overstep(overstep);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::armor_debug;
    use crate::combat_view;
    use crate::scenario_run;
    use crate::selection;
    use crate::simulation::advance;
    use crate::soldier_view::{SoldierView, soldier_count, sync_soldiers};
    use crate::unit_shapes::{add_new_units, new_unit_shapes, remove_dead};
    use crate::unit_view::{record_positions, standing_position};
    use crate::wreck_view::sync_wrecks;
    use bevy::time::TimeUpdateStrategy;
    use sim::fixed::Fixed as SimFixed;
    use sim::hash::WorldHash;
    use sim::unit::UnitKind;
    use std::path::Path;
    use std::time::Duration;

    /// Приложение без окна с теми же системами тика, что в `main.rs`.
    /// Один кадр это шесть тиков.
    fn test_app(start: StartPoint, data_file: Option<DataFile>) -> App {
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let shapes = new_unit_shapes(&mut meshes, &mut materials);
        let sim_world = build_start_world(&start, data_file.as_ref());

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                200,
            )))
            .insert_resource(Time::<Fixed>::from_hz(30.0))
            .insert_resource(shapes)
            .insert_resource(sim_world)
            .insert_resource(start)
            .init_resource::<RestartRequest>()
            .init_resource::<Selection>()
            .init_resource::<CombatEffects>()
            .init_resource::<ArmorHits>()
            .init_resource::<OrderMarker>()
            .init_resource::<OrderDrag>()
            .add_systems(PreUpdate, restart.run_if(is_requested))
            .add_systems(
                FixedUpdate,
                (
                    advance,
                    combat_view::collect,
                    armor_debug::collect,
                    selection::forget_dead,
                    remove_dead,
                    sync_wrecks,
                    add_new_units,
                    sync_soldiers,
                    record_positions,
                )
                    .chain(),
            );
        if let Some(data_file) = data_file {
            app.insert_resource(data_file);
        }
        app
    }

    fn game_app() -> App {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let map = crate::simulation::load_map(&format!("{root}/{}", crate::simulation::MAP_PATH))
            .expect("the map of the repository");
        let path = format!("{root}/{}", crate::data_file::DATA_PATH);
        let (data_file, _) = crate::data_file::load(&path).expect("the file of the repository");
        test_app(StartPoint::Game { map }, Some(data_file))
    }

    /// Сценарий, в котором стреляют и гибнут.
    fn scenario_app() -> (App, WorldHash) {
        app_of("scenarios/enemy_line.txt")
    }

    fn app_of(path: &str) -> (App, WorldHash) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (scenario, map) = scenario_run::load(&root, path).expect("a file of the repository");
        let expected = scenario::run::run_scenario(&scenario, &map).hash;
        let run = scenario_run::new_scenario_run(path, &scenario);
        let mut app = test_app(StartPoint::Scenario { scenario, map }, None);
        app.insert_resource(run);
        (app, expected)
    }

    fn sim(app: &App) -> &sim::world::World {
        &app.world().resource::<SimWorld>().world
    }

    fn frames(app: &mut App, count: u32) {
        for _ in 0..count {
            app.update();
        }
    }

    /// Рестарт без единого тика после него: видно, что сделал он сам.
    fn restart_frame(app: &mut App) {
        app.world_mut().resource_mut::<RestartRequest>().requested = true;
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        app.update();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            200,
        )));
        assert!(!app.world().resource::<RestartRequest>().requested);
    }

    /// Проверяет, что у каждого юнита мира одна форма, на своём месте
    /// и своего вида: у машины корпус, у отряда бойцы по числу живых.
    fn assert_shapes_match_the_world(app: &mut App) {
        let mut soldiers = app
            .world_mut()
            .query_filtered::<&ChildOf, With<SoldierView>>();
        let mut query = app
            .world_mut()
            .query::<(Entity, &UnitView, &Transform, Option<&Mesh3d>)>();
        let world = &app.world().resource::<SimWorld>().world;
        let shapes = app.world().resource::<UnitShapes>();
        let mut count = 0;
        for (entity, view, transform, mesh) in query.iter(app.world()) {
            count += 1;
            let unit = world.units.get(view.id).expect("the shape has a unit");
            let expected = match unit.kind {
                UnitKind::Infantry => None,
                UnitKind::Vehicle | UnitKind::Artillery => Some(&shapes.vehicle_mesh),
            };
            assert_eq!(mesh.map(|mesh| &mesh.0), expected);
            let figures = soldiers
                .iter(app.world())
                .filter(|parent| parent.parent() == entity)
                .count();
            let alive = usize::try_from(soldier_count(world, unit)).expect("a small number");
            assert_eq!(figures, alive);
            let place = standing_position(&world.map, unit.position);
            let shift = transform.translation - place;
            assert!(Vec2::new(shift.x, shift.z).length() < 0.001, "{shift}");
            // Не едет сюда со старого места.
            assert_eq!(view.previous, view.current);
        }
        assert_eq!(count, world.units.len());
    }

    #[test]
    fn game_starts_again_from_the_same_world() {
        let mut app = game_app();
        let start_hash = sim(&app).hash();
        frames(&mut app, 50);
        assert_ne!(sim(&app).hash(), start_hash);

        restart_frame(&mut app);
        assert_eq!(sim(&app).tick.raw(), 0);
        assert_eq!(sim(&app).hash(), start_hash);
        assert_shapes_match_the_world(&mut app);
    }

    #[test]
    fn scenario_gives_the_same_hash_again_and_stops_again() {
        let (mut app, expected) = scenario_app();
        for attempt in 0..2 {
            // 900 тиков это 150 кадров; остальные показывают, что прогон
            // стоит на последнем тике.
            frames(&mut app, 170);
            assert_eq!(sim(&app).tick.raw(), 900, "attempt {attempt}");
            assert_eq!(sim(&app).hash(), expected, "attempt {attempt}");
            assert!(app.world().resource::<ScenarioRun>().hold);
            assert!(app.world().resource::<Time<Virtual>>().is_paused());

            restart_frame(&mut app);
            assert_eq!(sim(&app).tick.raw(), 0);
            assert!(!app.world().resource::<ScenarioRun>().hold);
            assert!(!app.world().resource::<Time<Virtual>>().is_paused());
        }
    }

    #[test]
    fn shapes_are_rebuilt_and_wrecks_disappear() {
        // Здесь гибнет машина, и от неё остаётся остов.
        let (mut app, _) = app_of("scenarios/attack.txt");
        let units_at_start = sim(&app).units.len();
        // Машина гибнет на 15-й секунде, остов лежит минуту, а прошло
        // полминуты.
        frames(&mut app, 150);
        let killed = units_at_start - sim(&app).units.len();
        assert!(killed > 0, "the scenario must kill somebody");
        let mut wrecks = app.world_mut().query::<&WreckView>();
        assert!(wrecks.iter(app.world()).count() > 0);

        restart_frame(&mut app);
        assert_eq!(wrecks.iter(app.world()).count(), 0);
        assert_eq!(sim(&app).units.len(), units_at_start);
        assert_shapes_match_the_world(&mut app);
    }

    #[test]
    fn everything_about_the_old_world_is_forgotten() {
        let (mut app, _) = scenario_app();
        frames(&mut app, 20);
        let id = sim(&app).units.iter().next().expect("somebody lives").id;
        app.world_mut().resource_mut::<Selection>().units = vec![id];
        app.world_mut().resource_mut::<OrderMarker>().point = Some(Vec3::ONE);
        app.world_mut().resource_mut::<OrderDrag>().active =
            Some(crate::order_drag::tests::some_drag());
        app.world_mut().resource_mut::<ScenarioRun>().modified = true;
        assert!(!app.world().resource::<CombatEffects>().is_empty());
        let mut time = app.world_mut().resource_mut::<Time<Virtual>>();
        time.set_relative_speed(4.0);
        time.pause();

        restart_frame(&mut app);
        let world = app.world();
        assert!(world.resource::<Selection>().units.is_empty());
        assert_eq!(world.resource::<OrderMarker>().point, None);
        assert!(world.resource::<OrderDrag>().active.is_none());
        assert!(!world.resource::<ScenarioRun>().modified);
        assert!(world.resource::<CombatEffects>().is_empty());
        assert_eq!(world.resource::<Time<Fixed>>().overstep(), Duration::ZERO);
        // Время пошло, а скорость осталась.
        assert!(!world.resource::<Time<Virtual>>().is_paused());
        assert_eq!(world.resource::<Time<Virtual>>().relative_speed(), 4.0);
    }

    #[test]
    fn armor_marks_of_the_old_world_are_forgotten() {
        // Здесь машины с бронёй, и первые попадания уже на первой секунде.
        let (mut app, _) = app_of("scenarios/modules.txt");
        frames(&mut app, 10);
        assert!(!app.world().resource::<ArmorHits>().is_empty());
        restart_frame(&mut app);
        assert!(app.world().resource::<ArmorHits>().is_empty());
    }

    #[test]
    fn new_game_takes_the_last_good_data() {
        let mut app = game_app();
        frames(&mut app, 2);
        let mut data_file = app.world_mut().resource_mut::<DataFile>();
        data_file.game_data.infantry.weight = SimFixed::from_int(2);
        data_file.game_data.infantry.max_health = 77;
        data_file.status = DataStatus::Reloaded { tick: 12 };

        restart_frame(&mut app);
        let world = sim(&app);
        assert_eq!(world.game_data.infantry.weight, SimFixed::from_int(2));
        let infantry = world
            .units
            .iter()
            .find(|unit| unit.kind == UnitKind::Infantry);
        assert_eq!(infantry.expect("the game has infantry").health, 77);
        let status = &app.world().resource::<DataFile>().status;
        assert_eq!(*status, DataStatus::Unchanged);

        // Сломанный файл: сообщение остаётся на экране.
        let broken = DataStatus::Broken {
            message: "oops".to_string(),
        };
        app.world_mut().resource_mut::<DataFile>().status = broken.clone();
        restart_frame(&mut app);
        assert_eq!(app.world().resource::<DataFile>().status, broken);
        assert_eq!(sim(&app).game_data.infantry.max_health, 77);
    }
}
