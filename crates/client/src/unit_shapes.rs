//! Формы юнитов: из чего они сделаны и как появляются на экране.
//!
//! Форма создаётся на каждый юнит мира. Для юнитов, стоящих с начала
//! игры, это делает `unit_view::setup` при запуске. Юнит, созданный
//! командой во время игры (`sim::spawn`), получает форму от системы
//! `add_new_units`, а форму погибшего убирает `remove_dead`: обе работают
//! сразу после шага мира и сверяют формы с юнитами.
//!
//! Сверка, а не события симуляции: события «юнит создан» в `sim` нет,
//! а сверка с самим миром не ошибётся, даже если событие пропущено.
//!
//! Сами формы (боец и его винтовка, корпус, башня и ствол техники, «нос») и материалы
//! создаются один раз и лежат в ресурсе `UnitShapes`: каждая сущность
//! держит указатель на общую форму, а не свою копию. У пехоты форм столько,
//! сколько бойцов живо, за этим следит `soldier_view`. Размеры форм
//! и расчёт позы описаны в `unit_pose`.

use bevy::prelude::*;
use sim::unit::{Side, Unit, UnitId, UnitKind};
use sim::world::World as SimState;

use crate::player::PLAYER_SIDE;
use crate::simulation::SimWorld;
use crate::soldier_view::{
    RIFLE_LENGTH, RIFLE_THICKNESS, SOLDIER_HEIGHT, SOLDIER_RADIUS, add_soldiers, soldier_count,
};
use crate::turret_view::{
    BARREL_LENGTH, BARREL_THICKNESS, TURRET_HEIGHT, TURRET_SIDE, TurretView, barrel_offset,
    turret_offset, turret_rotation,
};
use crate::unit_pose::{
    NOSE_HEIGHT, NOSE_LENGTH, NOSE_WIDTH, VEHICLE_HEIGHT, VEHICLE_LENGTH, VEHICLE_WIDTH,
    nose_offset, unit_pose, vehicle_mesh_offset,
};
use crate::unit_view::{UnitFacing, UnitView};

/// Метка на форме чужого юнита. Рамка выделения таких пропускает.
///
/// Метка, а не поле в `UnitView`: сторона юнита не меняется, и записать
/// её достаточно один раз, при создании формы.
#[derive(Component)]
pub struct EnemyShape;

/// Цвет формы: тёплый светлый, хорошо виден на зелёной земле.
const SHAPE_COLOR: Color = Color::srgb(0.85, 0.75, 0.45);

/// Цвет формы противника: красный, не спутать ни с землёй, ни со своими.
const ENEMY_COLOR: Color = Color::srgb(0.8, 0.25, 0.2);

/// Цвет «носа»: тёмный, заметен на светлой форме.
const NOSE_COLOR: Color = Color::srgb(0.2, 0.2, 0.22);

/// Цвет остова: гарь. Чья была машина, уже не важно.
const WRECK_COLOR: Color = Color::srgb(0.1, 0.09, 0.08);

/// Ствол гаубицы, метры: длиннее и толще танкового, чтобы артиллерию
/// узнавали издали.
const HOWITZER_LENGTH: f32 = 2.8;
const HOWITZER_THICKNESS: f32 = 0.3;

/// Насколько ствол задран, радианы: 35 градусов. Это только картинка,
/// угла возвышения в симуляции нет.
const HOWITZER_ELEVATION: f32 = 0.61;

/// Общие формы и материалы юнитов. `Handle` это указатель на форму
/// или материал в хранилище Bevy.
#[derive(Resource)]
pub struct UnitShapes {
    pub soldier_mesh: Handle<Mesh>,
    pub rifle_mesh: Handle<Mesh>,
    pub vehicle_mesh: Handle<Mesh>,
    pub nose_mesh: Handle<Mesh>,
    pub turret_mesh: Handle<Mesh>,
    pub barrel_mesh: Handle<Mesh>,
    pub howitzer_mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    pub enemy_material: Handle<StandardMaterial>,
    pub nose_material: Handle<StandardMaterial>,
    pub wreck_material: Handle<StandardMaterial>,
}

/// Создаёт формы и материалы. Вызывается один раз при запуске.
pub fn new_unit_shapes(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> UnitShapes {
    // Ось цилиндра вертикальна. У корпуса длина идёт вдоль оси X: это
    // перёд формы (`unit_pose`).
    let soldier_mesh = meshes.add(Cylinder::new(SOLDIER_RADIUS, SOLDIER_HEIGHT));
    let rifle_mesh = meshes.add(Cuboid::new(RIFLE_LENGTH, RIFLE_THICKNESS, RIFLE_THICKNESS));
    // Корпус ниже коробки юнита, поэтому его вершины сдвинуты вниз: дно
    // формы и дно коробки на одной высоте под центром сущности.
    let hull = Cuboid::new(VEHICLE_LENGTH, VEHICLE_HEIGHT, VEHICLE_WIDTH);
    let vehicle_mesh = meshes.add(Mesh::from(hull).translated_by(vehicle_mesh_offset()));
    let nose_mesh = meshes.add(Cuboid::new(NOSE_LENGTH, NOSE_HEIGHT, NOSE_WIDTH));
    let turret_mesh = meshes.add(Cuboid::new(TURRET_SIDE, TURRET_HEIGHT, TURRET_SIDE));
    let barrel = Cuboid::new(BARREL_LENGTH, BARREL_THICKNESS, BARREL_THICKNESS);
    let barrel_mesh = meshes.add(barrel);
    let howitzer = Cuboid::new(HOWITZER_LENGTH, HOWITZER_THICKNESS, HOWITZER_THICKNESS);
    let howitzer_mesh = meshes.add(howitzer);

    UnitShapes {
        soldier_mesh,
        rifle_mesh,
        vehicle_mesh,
        nose_mesh,
        turret_mesh,
        barrel_mesh,
        howitzer_mesh,
        material: materials.add(SHAPE_COLOR),
        enemy_material: materials.add(ENEMY_COLOR),
        nose_material: materials.add(NOSE_COLOR),
        wreck_material: materials.add(WRECK_COLOR),
    }
}

/// Материал формы юнита этой стороны.
pub fn side_material(shapes: &UnitShapes, side: Side) -> Handle<StandardMaterial> {
    // `clone` указателя дёшев: копируется ссылка, счётчик владельцев
    // растёт на один. Сам материал не копируется.
    if side == PLAYER_SIDE {
        shapes.material.clone()
    } else {
        shapes.enemy_material.clone()
    }
}

/// Создаёт форму юнита `unit` в его нынешней позе.
pub fn spawn_shape(commands: &mut Commands, shapes: &UnitShapes, world: &SimState, unit: &Unit) {
    let pose = unit_pose(&world.map, unit);
    let mut shape = commands.spawn((
        UnitView {
            id: unit.id,
            // Юнит ниоткуда не приехал: прошлая поза равна нынешней.
            previous: pose.centre,
            current: pose.centre,
        },
        UnitFacing {
            previous: pose.rotation,
            current: pose.rotation,
        },
        Transform::from_translation(pose.centre).with_rotation(pose.rotation),
        // У отряда своей формы нет, но видимость нужна: дочерние берут
        // её у родителя.
        Visibility::default(),
    ));
    if unit.side != PLAYER_SIDE {
        shape.insert(EnemyShape);
    }
    match unit.kind {
        UnitKind::Infantry => {
            let squad = shape.id();
            let count = soldier_count(world, unit);
            add_soldiers(commands, shapes, squad, unit, 0..count);
        }
        UnitKind::Vehicle => {
            add_hull(&mut shape, shapes, unit);
            // Башня того же цвета, что корпус, ствол тёмный, как «нос».
            // Ствол дочерний у башни и поворачивается вместе с ней.
            let rotation = turret_rotation(unit);
            shape.with_child((
                TurretView {
                    id: unit.id,
                    previous: rotation,
                    current: rotation,
                },
                Mesh3d(shapes.turret_mesh.clone()),
                MeshMaterial3d(side_material(shapes, unit.side)),
                Transform::from_translation(turret_offset()).with_rotation(rotation),
                children![(
                    Mesh3d(shapes.barrel_mesh.clone()),
                    MeshMaterial3d(shapes.nose_material.clone()),
                    Transform::from_translation(barrel_offset()),
                )],
            ));
        }
        UnitKind::Artillery => {
            add_hull(&mut shape, shapes, unit);
            // Башни нет: ствол закреплён на корпусе и поворачивается с ним.
            shape.with_child((
                Mesh3d(shapes.howitzer_mesh.clone()),
                MeshMaterial3d(shapes.nose_material.clone()),
                howitzer_transform(),
            ));
        }
    }
}

/// Даёт машине корпус и «нос» на нём.
fn add_hull(shape: &mut EntityCommands, shapes: &UnitShapes, unit: &Unit) {
    shape.insert((
        Mesh3d(shapes.vehicle_mesh.clone()),
        MeshMaterial3d(side_material(shapes, unit.side)),
    ));
    // «Нос» это дочерняя сущность: её место задано относительно
    // формы, и Bevy сам двигает и поворачивает её вместе с формой.
    shape.with_child((
        Mesh3d(shapes.nose_mesh.clone()),
        MeshMaterial3d(shapes.nose_material.clone()),
        Transform::from_translation(nose_offset()),
    ));
}

/// Место ствола гаубицы относительно центра корпуса: задран вверх, казённик
/// стоит на крыше позади середины.
fn howitzer_transform() -> Transform {
    let rotation = Quat::from_rotation_z(HOWITZER_ELEVATION);
    let hull_top = vehicle_mesh_offset().y + VEHICLE_HEIGHT / 2.0;
    let breech = Vec3::new(-0.6, hull_top + 0.2, 0.0);
    // Центр бруска впереди казённика на половину длины.
    let centre = breech + rotation * Vec3::X * (HOWITZER_LENGTH / 2.0);
    Transform::from_translation(centre).with_rotation(rotation)
}

/// Убирает формы юнитов, которых в мире больше нет. Работает
/// в `FixedUpdate` сразу после `simulation::advance`.
pub fn remove_dead(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    views: Query<(Entity, &UnitView)>,
) {
    for (entity, view) in &views {
        if sim_world.world.units.get(view.id).is_none() {
            // Вместе с формой уходят её «нос» и башня: `despawn` удаляет сущность
            // со всеми дочерними.
            commands.entity(entity).despawn();
        }
    }
}

/// Создаёт формы юнитам, появившимся в мире после запуска. Работает
/// в `FixedUpdate` после `remove_dead` и перед
/// `unit_view::record_positions`.
pub fn add_new_units(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    shapes: Res<UnitShapes>,
    views: Query<&UnitView>,
) {
    let world = &sim_world.world;
    // Формы погибших уже убраны, значит каждая форма принадлежит живому.
    // Поэтому равные числа значат, что форма есть у всех: так на любом
    // тике, кроме тика, где кто-то появился.
    if views.iter().count() == world.units.len() {
        return;
    }

    // У кого форма уже есть.
    let mut shown: Vec<UnitId> = Vec::new();
    for view in &views {
        shown.push(view.id);
    }
    for unit in world.units.iter() {
        if !shown.contains(&unit.id) {
            spawn_shape(&mut commands, &shapes, world, unit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use crate::unit_view::{record_positions, setup};
    use bevy::time::TimeUpdateStrategy;
    use sim::command::Command;
    use sim::map::{CellCoord, Map};
    use sim::tick::Tick;
    use sim::vec2::Vec2Fixed;
    use std::time::Duration;

    const TICK: Duration = Duration::from_millis(40);

    /// Ставит команду создания на тик `tick`.
    fn order_spawn(world: &mut sim::world::World, tick: u32, kind: UnitKind, x: i32, y: i32) {
        world.schedule_command(
            Tick::from_raw(tick),
            Command::SpawnUnit {
                kind,
                side: PLAYER_SIDE,
                position: Vec2Fixed::from_ints(x, y),
            },
        );
    }

    /// Мир на ровной карте с одним пехотинцем, стоящим с начала.
    fn world_with_one_unit() -> sim::world::World {
        let mut world = sim::world::World::new(1, Map::new(16, 16));
        world.units.spawn(Vec2Fixed::from_ints(4, 4));
        world
    }

    /// Приложение Bevy без окна: мир и те же системы `FixedUpdate`,
    /// что в `main.rs`. Каждый `app.update()` после первого это один тик.
    fn test_app(world: sim::world::World) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(TICK))
            .insert_resource(SimWorld { world })
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(
                FixedUpdate,
                (advance, remove_dead, add_new_units, record_positions).chain(),
            );
        // Первый кадр: создаются формы стоящих с начала, Bevy запоминает
        // начало отсчёта.
        app.update();
        app
    }

    fn tick_of(app: &App) -> u32 {
        app.world().resource::<SimWorld>().world.tick.raw()
    }

    /// Номера юнитов, у которых есть форма, по возрастанию.
    fn shown_units(app: &mut App) -> Vec<u32> {
        let mut query = app.world_mut().query::<&UnitView>();
        let mut indices: Vec<u32> = query.iter(app.world()).map(|view| view.id.index).collect();
        indices.sort();
        indices
    }

    #[test]
    fn unit_spawned_by_a_command_gets_a_shape_on_the_same_tick() {
        let mut world = world_with_one_unit();
        order_spawn(&mut world, 2, UnitKind::Vehicle, 20, 12);
        let mut app = test_app(world);
        assert_eq!(shown_units(&mut app), vec![0]);

        // Шаги тиков 0 и 1: команде ещё рано.
        app.update();
        app.update();
        assert_eq!(tick_of(&app), 2);
        assert_eq!(shown_units(&mut app), vec![0]);

        // Шаг тика 2 создаёт юнит, и форма появляется в том же кадре.
        app.update();
        assert_eq!(shown_units(&mut app), vec![0, 1]);

        let sim_world = app.world().resource::<SimWorld>();
        let unit = sim_world
            .world
            .units
            .iter()
            .nth(1)
            .expect("юнит создан")
            .clone();
        let pose = unit_pose(&sim_world.world.map, &unit);
        let vehicle_mesh = app.world().resource::<UnitShapes>().vehicle_mesh.clone();

        let mut query = app
            .world_mut()
            .query::<(&UnitView, &UnitFacing, &Mesh3d, &Transform, &Children)>();
        let mut found = false;
        for (view, facing, mesh, transform, children) in query.iter(app.world()) {
            if view.id != unit.id {
                continue;
            }
            found = true;
            assert_eq!(mesh.0, vehicle_mesh);
            assert_eq!(view.current, pose.centre);
            assert_eq!(view.previous, pose.centre);
            assert_eq!(facing.current, pose.rotation);
            assert_eq!(facing.previous, pose.rotation);
            assert_eq!(transform.translation, pose.centre);
            // Дочерние «нос» и башня.
            assert_eq!(children.len(), 2);
        }
        assert!(found, "у нового юнита есть форма");
    }

    #[test]
    fn several_units_of_one_tick_get_one_shape_each_and_no_duplicates_later() {
        let mut world = world_with_one_unit();
        order_spawn(&mut world, 0, UnitKind::Infantry, 10, 20);
        order_spawn(&mut world, 0, UnitKind::Vehicle, 16, 20);
        order_spawn(&mut world, 0, UnitKind::Infantry, 22, 20);
        let mut app = test_app(world);

        app.update();
        assert_eq!(shown_units(&mut app), vec![0, 1, 2, 3]);
        for _ in 0..50 {
            app.update();
        }
        assert_eq!(shown_units(&mut app), vec![0, 1, 2, 3]);
    }

    #[test]
    fn shape_of_the_dead_is_gone_on_the_same_tick() {
        let mut world = world_with_one_unit();
        let dies = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let mut app = test_app(world);
        assert_eq!(shown_units(&mut app), vec![0, 1]);

        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim::damage::apply_damage(&mut sim_world.world, dies, 1000);
        app.update();
        assert_eq!(shown_units(&mut app), vec![0]);
        // «Нос» погибшего тоже исчез: остались одна форма и один нос.
        let mut meshes = app.world_mut().query::<&Mesh3d>();
        assert_eq!(meshes.iter(app.world()).count(), 2);
    }

    #[test]
    fn new_unit_in_the_slot_of_the_dead_gets_its_own_shape() {
        // Гибель в тике 0, создание в тике 1. За один кадр проходят оба
        // тика: формы сверяются после каждого.
        let mut world = world_with_one_unit();
        let dies = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        order_spawn(&mut world, 1, UnitKind::Vehicle, 20, 20);
        sim::damage::apply_damage(&mut world, dies, 1000);
        let mut app = test_app(world);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(TICK * 2));
        app.update();

        assert_eq!(tick_of(&app), 2);
        let mut query = app.world_mut().query::<&UnitView>();
        let mut ids: Vec<UnitId> = query.iter(app.world()).map(|view| view.id).collect();
        ids.sort_by_key(|id| id.index);
        assert_eq!(ids.len(), 2);
        assert_eq!((ids[1].index, ids[1].generation), (1, 1));
    }

    #[test]
    fn enemy_shape_has_its_own_material_and_mark() {
        let mut world = world_with_one_unit();
        let enemy = world.create_unit(
            Vec2Fixed::from_ints(10, 10),
            UnitKind::Vehicle,
            crate::player::ENEMY_SIDE,
        );
        let mut app = test_app(world);
        let enemy_material = app.world().resource::<UnitShapes>().enemy_material.clone();

        let mut query = app.world_mut().query::<(
            &UnitView,
            Option<&MeshMaterial3d<StandardMaterial>>,
            Has<EnemyShape>,
        )>();
        let mut checked = 0;
        for (view, material, is_enemy) in query.iter(app.world()) {
            // Свой здесь пехотинец: цвет не у отряда, а у бойцов, его
            // проверяет `soldier_view`.
            let expected = if view.id == enemy {
                Some(&enemy_material)
            } else {
                None
            };
            assert_eq!(material.map(|material| &material.0), expected);
            assert_eq!(is_enemy, view.id == enemy);
            checked += 1;
        }
        assert_eq!(checked, 2);
    }

    #[test]
    fn skipped_spawn_command_gives_no_shape() {
        let mut world = world_with_one_unit();
        // Клетка (5, 5) это точки от 10 до 12 по обеим осям.
        world.map.set_passable(CellCoord { x: 5, y: 5 }, false);
        order_spawn(&mut world, 0, UnitKind::Vehicle, 11, 11);
        let mut app = test_app(world);

        for _ in 0..3 {
            app.update();
        }
        assert_eq!(shown_units(&mut app), vec![0]);
    }

    #[test]
    fn shapes_of_spawned_units_follow_them() {
        // Двое в одной точке: симуляция разводит их вдоль оси x.
        let mut world = sim::world::World::new(1, Map::new(16, 16));
        order_spawn(&mut world, 0, UnitKind::Infantry, 16, 16);
        order_spawn(&mut world, 0, UnitKind::Infantry, 16, 16);
        let mut app = test_app(world);
        for _ in 0..5 {
            app.update();
        }

        let mut positions = Vec::new();
        let sim_world = app.world().resource::<SimWorld>();
        for unit in sim_world.world.units.iter() {
            positions.push((unit.id, crate::unit_view::world_position(unit.position)));
        }
        assert_eq!(positions.len(), 2);
        assert_ne!(positions[0].1, positions[1].1, "юниты разошлись");

        let mut query = app.world_mut().query::<&UnitView>();
        for view in query.iter(app.world()) {
            for (id, position) in &positions {
                if *id == view.id {
                    assert_eq!(view.current, *position);
                }
            }
        }
    }

    #[test]
    fn spawn_scenario_ends_up_with_a_shape_for_every_unit() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (scenario, map) = crate::scenario_run::load(&root, "scenarios/spawn.txt")
            .expect("сценарий из репозитория");
        let world = scenario::run::build_world(&scenario, map);
        let mut app = test_app(world);
        assert_eq!(shown_units(&mut app).len(), 3);

        // Последняя команда создания стоит на тике 120.
        for _ in 0..130 {
            app.update();
        }
        assert_eq!(shown_units(&mut app).len(), 12);
        assert_eq!(app.world().resource::<SimWorld>().world.units.len(), 12);
    }
}
