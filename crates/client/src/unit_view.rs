//! Отрисовка юнитов: форма на каждый юнит и плавное движение между тиками.
//!
//! Пехота это цилиндр, техника это длинный низкий корпус; у обоих сверху
//! спереди тёмный брусок, «нос», по которому виден курс. Размеры форм
//! и расчёт позы (центр и поворот) лежат в `unit_pose`. В именах
//! и комментариях ниже форма по-прежнему называется кубом: так она
//! появилась, и выделение до сих пор ищет юнит по коробке `CUBE_SIZE`.
//!
//! Симуляция считает 30 раз в секунду, экран рисует 60 или 120. Если
//! ставить куб в позицию юнита как есть, он двигался бы рывками 30 раз
//! в секунду. Поэтому куб помнит две позиции, на прошлом тике
//! и на последнем, и каждый кадр встаёт между ними: на ту долю пути,
//! какая часть тика уже прошла (интерполяция). С поворотом то же самое:
//! два поворота и положение между ними.
//!
//! Цена: куб показывает мир с опозданием до одного тика (33 мс).
//! Угадывать будущее (экстраполяция) хуже: куб проскакивал бы точку
//! остановки и дёргался назад.
//!
//! Здесь же единственное место, где числа симуляции (`Fixed`) становятся
//! `f32` для рендера. Обратный перевод разрешён в одном месте: когда
//! приказ игрока становится командой (модуль `orders`, решение № 32).
//!
//! Оси (решение № 31 в docs/decisions.md): точка симуляции (x, y) это
//! точка Bevy (x, высота, -y). Ось y симуляции уходит от камеры. Минус
//! нужен: без него картина сверху была бы зеркальной.
//!
//! Куб стоит на рельефе: высоту земли под ним даёт `ground_height`.
//! Между тиками он идёт по прямой между двумя точками. Корпус техники
//! на склоне наклоняется, пехота стоит прямо (`unit_pose`).
//!
//! Кубы создаются один раз при запуске: юниты пока не появляются
//! и не гибнут во время игры.

use bevy::prelude::*;
// У Bevy есть свой `Fixed` (метка времени с постоянным шагом,
// `Time<Fixed>`), поэтому число симуляции получает здесь другое имя.
use sim::fixed::{FRACTION_BITS, Fixed as SimFixed};
use sim::map::Map;
use sim::unit::{UnitId, UnitKind};
use sim::vec2::Vec2Fixed;

use crate::ground_height::ground_height;
use crate::simulation::SimWorld;
use crate::unit_pose::{
    INFANTRY_HEIGHT, INFANTRY_RADIUS, NOSE_HEIGHT, NOSE_LENGTH, NOSE_WIDTH, VEHICLE_HEIGHT,
    VEHICLE_LENGTH, VEHICLE_WIDTH, nose_offset, unit_pose, vehicle_mesh_offset,
};

/// Сторона коробки юнита в метрах: в неё вписан цилиндр пехоты, по ней
/// выделение ищет юнит под курсором (`selection`). Центр формы любого
/// вида стоит на половину этой стороны выше земли.
pub const CUBE_SIZE: f32 = 2.0;

/// Цвет куба: тёплый светлый, хорошо виден на зелёной земле.
const CUBE_COLOR: Color = Color::srgb(0.85, 0.75, 0.45);

/// Цвет «носа»: тёмный, заметен на светлой форме.
const NOSE_COLOR: Color = Color::srgb(0.2, 0.2, 0.22);

/// Куб юнита. Позиции уже в координатах Bevy: перевод из `Fixed`
/// делается раз в тик, а не на каждом кадре.
#[derive(Component)]
pub struct UnitView {
    /// Какой юнит симуляции этот куб показывает.
    pub id: UnitId,
    /// Где юнит был на прошлом тике.
    pub previous: Vec3,
    /// Где он на последнем тике.
    pub current: Vec3,
}

/// Поворот формы юнита: на прошлом тике и на последнем. Отдельный
/// компонент, а не поля `UnitView`: поворот появился позже (шаг 6.5.4),
/// и тесты выделения создают `UnitView` без него.
#[derive(Component)]
pub struct UnitFacing {
    pub previous: Quat,
    pub current: Quat,
}

/// Число симуляции как `f32` для рендера.
///
/// Сначала в `f64`: он хранит без потерь целые до 2^53, то есть позиции
/// до двух миллионов единиц от центра. Потом в `f32`, которым считает
/// видеокарта; здесь точность теряется, и для картинки это нормально.
pub fn fixed_to_f32(value: SimFixed) -> f32 {
    // В `SimFixed` число хранится умноженным на 2^FRACTION_BITS.
    let scale = (1_u64 << FRACTION_BITS) as f64;
    let units = value.raw() as f64 / scale;
    units as f32
}

/// Точка симуляции в координатах Bevy: центр куба, стоящего на земле
/// высоты 0.
pub fn world_position(position: Vec2Fixed) -> Vec3 {
    Vec3::new(
        fixed_to_f32(position.x),
        // Центр куба на половину стороны выше земли.
        CUBE_SIZE / 2.0,
        -fixed_to_f32(position.y),
    )
}

/// Центр куба, стоящего на рельефе карты в этой точке симуляции.
pub fn standing_position(map: &Map, position: Vec2Fixed) -> Vec3 {
    let mut centre = world_position(position);
    centre.y += ground_height(map, centre.x, centre.z);
    centre
}

/// Создаёт по форме на каждый юнит мира. Выполняется один раз при запуске.
pub fn setup(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Формы и материалы одни на все юниты. `add` возвращает указатель
    // на них (`Handle`), и у каждого юнита своя копия указателя, а не формы.
    // Ось цилиндра вертикальна. У корпуса длина идёт вдоль оси X: это
    // перёд формы (`unit_pose`).
    let infantry_mesh = meshes.add(Cylinder::new(INFANTRY_RADIUS, INFANTRY_HEIGHT));
    // Корпус ниже цилиндра, поэтому его вершины сдвинуты вниз: дно
    // обеих форм на одной высоте под центром сущности.
    let hull = Cuboid::new(VEHICLE_LENGTH, VEHICLE_HEIGHT, VEHICLE_WIDTH);
    let vehicle_mesh = meshes.add(Mesh::from(hull).translated_by(vehicle_mesh_offset()));
    let nose_mesh = meshes.add(Cuboid::new(NOSE_LENGTH, NOSE_HEIGHT, NOSE_WIDTH));
    let material = materials.add(CUBE_COLOR);
    let nose_material = materials.add(NOSE_COLOR);

    for unit in sim_world.world.units.iter() {
        let pose = unit_pose(&sim_world.world.map, unit);
        // `clone` указателя дёшев: копируется ссылка, счётчик
        // владельцев растёт на один. Сама форма не копируется.
        let mesh = match unit.kind {
            UnitKind::Infantry => infantry_mesh.clone(),
            UnitKind::Vehicle => vehicle_mesh.clone(),
        };
        commands.spawn((
            UnitView {
                id: unit.id,
                // До первого тика юнит никуда не двигался.
                previous: pose.centre,
                current: pose.centre,
            },
            UnitFacing {
                previous: pose.rotation,
                current: pose.rotation,
            },
            Mesh3d(mesh),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(pose.centre).with_rotation(pose.rotation),
            // «Нос» это дочерняя сущность: её место задано относительно
            // формы, и Bevy сам двигает и поворачивает её вместе с формой.
            children![(
                Mesh3d(nose_mesh.clone()),
                MeshMaterial3d(nose_material.clone()),
                Transform::from_translation(nose_offset(unit.kind)),
            )],
        ));
    }
}

/// Запоминает позы юнитов после шага симуляции. Работает
/// в `FixedUpdate` строго после `simulation::advance`.
pub fn record_positions(
    sim_world: Res<SimWorld>,
    mut views: Query<(&mut UnitView, &mut UnitFacing)>,
) {
    for (mut view, mut facing) in &mut views {
        let unit = match sim_world.world.units.get(view.id) {
            Some(unit) => unit,
            // Гибели юнитов ещё нет. Когда появится, куб нужно будет
            // убирать; до тех пор оставшийся куб это ошибка, а не норма.
            None => panic!("record_positions: unit {:?} is gone", view.id),
        };
        let pose = unit_pose(&sim_world.world.map, unit);
        view.previous = view.current;
        view.current = pose.centre;
        facing.previous = facing.current;
        facing.current = pose.rotation;
    }
}

/// Каждый кадр ставит куб между позами прошлого и последнего тика.
pub fn interpolate(
    fixed_time: Res<Time<Fixed>>,
    mut views: Query<(&UnitView, &UnitFacing, &mut Transform)>,
) {
    // Какая часть тика прошла с последнего шага: от 0 до 1.
    // Больше 1 бывает на один кадр, когда на паузе нажата точка: тик уже
    // лежит в копилке времени, но шаг ещё не сделан. Тогда куб ждёт
    // в последней известной позиции, а не едет дальше неё.
    let fraction = fixed_time.overstep_fraction().min(1.0);

    for (view, facing, mut transform) in &mut views {
        transform.translation = view.previous.lerp(view.current, fraction);
        // `slerp` ведёт поворот по кратчайшей дуге с постоянной угловой
        // скоростью; обычная прямая (`lerp`) для поворотов не годится.
        transform.rotation = facing.previous.slerp(facing.current, fraction);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use bevy::time::TimeUpdateStrategy;
    use sim::command::Command;
    use sim::map::Map;
    use sim::tick::Tick;
    use std::time::Duration;

    // Сравнение `f32` через `==` в этих тестах законно: числа с дробной
    // частью из степеней двойки хранятся точно.

    #[test]
    fn fixed_becomes_the_same_number_in_f32() {
        assert_eq!(fixed_to_f32(SimFixed::ZERO), 0.0);
        assert_eq!(fixed_to_f32(SimFixed::ONE), 1.0);
        assert_eq!(fixed_to_f32(SimFixed::from_int(-2)), -2.0);
        assert_eq!(fixed_to_f32(SimFixed::from_ratio(1, 4)), 0.25);
        assert_eq!(fixed_to_f32(SimFixed::from_ratio(-5, 2)), -2.5);
    }

    #[test]
    fn sim_y_points_away_from_the_camera() {
        assert_eq!(
            world_position(Vec2Fixed::from_ints(3, 4)),
            Vec3::new(3.0, CUBE_SIZE / 2.0, -4.0)
        );
    }

    #[test]
    fn cube_stands_on_the_ground_under_it() {
        // Клетка (2, 2) поднята на 4 м: её углы на высоте 1 м, и центр
        // клетки, точка (5, 5), тоже на высоте 1 м.
        let mut map = Map::new(4, 4);
        map.set_elevation(sim::map::CellCoord { x: 2, y: 2 }, SimFixed::from_int(4));

        let on_the_hill = standing_position(&map, Vec2Fixed::from_ints(5, 5));
        assert_eq!(on_the_hill, Vec3::new(5.0, CUBE_SIZE / 2.0 + 1.0, -5.0));

        // На ровном месте и на ровной карте куб стоит как раньше.
        let on_the_flat = Vec2Fixed::from_ints(1, 1);
        assert_eq!(
            standing_position(&map, on_the_flat),
            world_position(on_the_flat)
        );
        assert_eq!(
            standing_position(&Map::new(4, 4), Vec2Fixed::from_ints(5, 5)),
            world_position(Vec2Fixed::from_ints(5, 5))
        );
    }

    /// Приложение Bevy без окна: мир, кубы и три системы отрисовки.
    /// Тик длится 40 мс, а не 1/30 секунды: половина от 40 мс это целое
    /// число наносекунд, и кадры по полтика не накапливают ошибку.
    /// В мире один юнит; он получает приказ сразу, на тике 0.
    fn test_app(frame: Duration) -> App {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let unit = world.units.spawn(near_point());
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit,
                target: far_point(),
            },
        );
        let sim_world = SimWorld { world };

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .insert_resource(sim_world)
            // Хранилища форм и материалов в настоящем клиенте создаёт
            // плагин рендера.
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(FixedUpdate, (advance, record_positions).chain())
            .add_systems(Update, interpolate);
        // Первый кадр: создаются кубы, Bevy запоминает начало отсчёта.
        app.update();
        app
    }

    const TICK: Duration = Duration::from_millis(40);

    /// Где юнит стоит в начале.
    fn near_point() -> Vec2Fixed {
        Vec2Fixed::from_ints(-15, -5)
    }

    /// Куда его шлёт приказ.
    fn far_point() -> Vec2Fixed {
        Vec2Fixed::from_ints(15, 10)
    }

    /// Где сейчас нарисован единственный куб и что он помнит.
    fn cube(app: &mut App) -> (Vec3, Vec3, Vec3) {
        let mut query = app.world_mut().query::<(&UnitView, &Transform)>();
        let (view, transform) = query.single(app.world()).expect("куб один");
        (transform.translation, view.previous, view.current)
    }

    /// Позиция юнита в мире, в координатах Bevy.
    fn unit_position(app: &App) -> Vec3 {
        let sim_world = app.world().resource::<SimWorld>();
        let unit = sim_world
            .world
            .units
            .iter()
            .next()
            .expect("юнит существует");
        world_position(unit.position)
    }

    #[test]
    fn cube_starts_where_the_unit_stands() {
        let mut app = test_app(TICK);
        let (drawn, previous, current) = cube(&mut app);
        assert_eq!(drawn, world_position(near_point()));
        assert_eq!(previous, drawn);
        assert_eq!(current, drawn);
    }

    #[test]
    fn at_the_start_of_a_tick_the_cube_shows_the_previous_tick() {
        // Кадр равен тику: после шага от тика не прошло ничего, доля 0.
        let mut app = test_app(TICK);
        for _ in 0..10 {
            let before = unit_position(&app);
            app.update();
            let (drawn, previous, current) = cube(&mut app);
            assert_eq!(previous, before);
            assert_eq!(current, unit_position(&app));
            assert_ne!(current, previous, "юнит едет");
            assert_eq!(drawn, previous);
        }
    }

    #[test]
    fn in_the_middle_of_a_tick_the_cube_is_halfway() {
        // Кадр равен половине тика: шаг делается на каждом втором кадре,
        // кадр после него приходится на середину тика.
        let mut app = test_app(TICK / 2);
        app.update(); // полтика, шага нет
        app.update(); // шаг, доля 0
        app.update(); // доля 1/2
        let (drawn, previous, current) = cube(&mut app);
        assert_ne!(current, previous, "юнит едет");

        let halfway = (previous + current) / 2.0;
        assert!(
            drawn.distance(halfway) < 1e-5,
            "куб в {drawn}, середина в {halfway}"
        );
    }

    #[test]
    fn cube_stops_exactly_at_the_target() {
        let mut app = test_app(TICK);
        // Путь занимает 135 тиков; с запасом.
        for _ in 0..150 {
            app.update();
        }
        let (drawn, previous, current) = cube(&mut app);
        assert_eq!(drawn, world_position(far_point()));
        assert_eq!(previous, drawn);
        assert_eq!(current, drawn);
    }

    /// Как `test_app`, но в мире одна единица техники с приказом
    /// на север: курс у неё на восток, и первые тики она разворачивается
    /// на месте.
    fn turning_vehicle_app(frame: Duration) -> App {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let unit = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(4, 4), UnitKind::Vehicle);
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit,
                target: Vec2Fixed::from_ints(4, 12),
            },
        );

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .insert_resource(SimWorld { world })
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(FixedUpdate, (advance, record_positions).chain())
            .add_systems(Update, interpolate);
        app.update();
        app
    }

    /// Поворот единственной формы: нарисованный, прошлого тика, последнего.
    fn facing(app: &mut App) -> (Quat, Quat, Quat) {
        let mut query = app
            .world_mut()
            .query::<(&UnitView, &UnitFacing, &Transform)>();
        let (_, facing, transform) = query.single(app.world()).expect("форма одна");
        (transform.rotation, facing.previous, facing.current)
    }

    #[test]
    fn every_unit_gets_one_shape_with_a_nose() {
        let mut app = turning_vehicle_app(TICK);
        let mut shapes = app.world_mut().query::<(&UnitView, &Children)>();
        let (_, children) = shapes.single(app.world()).expect("форма одна");
        assert_eq!(children.len(), 1);
    }

    #[test]
    fn shape_starts_facing_along_the_heading() {
        let mut app = turning_vehicle_app(TICK);
        let (drawn, previous, current) = facing(&mut app);
        // Курс нового юнита (1, 0): поворота нет.
        assert!((drawn * Vec3::X).distance(Vec3::X) < 1e-5);
        assert_eq!(previous, drawn);
        assert_eq!(current, drawn);
    }

    #[test]
    fn turning_vehicle_is_drawn_between_two_headings() {
        // Кадр равен половине тика: после нечётного числа кадров форма
        // нарисована на середине тика.
        let mut app = turning_vehicle_app(TICK / 2);
        let (start, _, _) = cube(&mut app);
        for _ in 0..11 {
            app.update();
        }

        let (drawn, previous, current) = facing(&mut app);
        // Техника доворачивает 3 градуса за тик.
        let step = previous.angle_between(current);
        assert!((step.to_degrees() - 3.0).abs() < 0.05, "шаг {step}");
        // Допуск в тысячную радиана: угол между близкими поворотами
        // в `f32` считается грубо.
        assert!((drawn.angle_between(previous) - step / 2.0).abs() < 1e-3);
        assert!((drawn.angle_between(current) - step / 2.0).abs() < 1e-3);

        // Последний поворот это курс юнита в симуляции.
        let sim_world = app.world().resource::<SimWorld>();
        let unit = sim_world
            .world
            .units
            .iter()
            .next()
            .expect("юнит существует");
        let by_heading =
            crate::unit_pose::upright_rotation(crate::unit_pose::heading_yaw(unit.heading));
        // Сравниваются направления носа, а не углы: так точнее.
        assert!((current * Vec3::X).distance(by_heading * Vec3::X) < 1e-4);

        // Разворот идёт на месте.
        let (position, _, _) = cube(&mut app);
        assert!(position.distance(start) < 1e-5);
    }
}
