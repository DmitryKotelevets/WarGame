//! Отрисовка юнитов: куб на каждый юнит и плавное движение между тиками.
//!
//! Симуляция считает 30 раз в секунду, экран рисует 60 или 120. Если
//! ставить куб в позицию юнита как есть, он двигался бы рывками 30 раз
//! в секунду. Поэтому куб помнит две позиции, на прошлом тике
//! и на последнем, и каждый кадр встаёт между ними: на ту долю пути,
//! какая часть тика уже прошла (интерполяция).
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
//! Между тиками он идёт по прямой между двумя точками и по склону
//! не наклоняется.
//!
//! Кубы создаются один раз при запуске: юниты пока не появляются
//! и не гибнут во время игры.

use bevy::prelude::*;
// У Bevy есть свой `Fixed` (метка времени с постоянным шагом,
// `Time<Fixed>`), поэтому число симуляции получает здесь другое имя.
use sim::fixed::{FRACTION_BITS, Fixed as SimFixed};
use sim::map::Map;
use sim::unit::UnitId;
use sim::vec2::Vec2Fixed;

use crate::ground_height::ground_height;
use crate::simulation::SimWorld;

/// Сторона куба в метрах. Заметен с высоты камеры, но не закрывает сцену.
/// По этому же размеру выделение ищет куб под курсором (`selection`).
pub const CUBE_SIZE: f32 = 2.0;

/// Цвет куба: тёплый светлый, хорошо виден на зелёной земле.
const CUBE_COLOR: Color = Color::srgb(0.85, 0.75, 0.45);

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

/// Создаёт по кубу на каждый юнит мира. Выполняется один раз при запуске.
pub fn setup(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Форма и материал одни на все кубы. `add` возвращает указатель
    // на них (`Handle`), и у каждого куба своя копия указателя, а не формы.
    let mesh = meshes.add(Cuboid::new(CUBE_SIZE, CUBE_SIZE, CUBE_SIZE));
    let material = materials.add(CUBE_COLOR);

    for unit in sim_world.world.units.iter() {
        let position = standing_position(&sim_world.world.map, unit.position);
        commands.spawn((
            UnitView {
                id: unit.id,
                // До первого тика юнит никуда не двигался.
                previous: position,
                current: position,
            },
            // `clone` указателя дёшев: копируется ссылка, счётчик
            // владельцев растёт на один. Сама форма не копируется.
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(position),
        ));
    }
}

/// Запоминает позиции юнитов после шага симуляции. Работает
/// в `FixedUpdate` строго после `simulation::advance`.
pub fn record_positions(sim_world: Res<SimWorld>, mut views: Query<&mut UnitView>) {
    for mut view in &mut views {
        let unit = match sim_world.world.units.get(view.id) {
            Some(unit) => unit,
            // Гибели юнитов ещё нет. Когда появится, куб нужно будет
            // убирать; до тех пор оставшийся куб это ошибка, а не норма.
            None => panic!("record_positions: unit {:?} is gone", view.id),
        };
        view.previous = view.current;
        view.current = standing_position(&sim_world.world.map, unit.position);
    }
}

/// Каждый кадр ставит куб между позициями прошлого и последнего тика.
pub fn interpolate(fixed_time: Res<Time<Fixed>>, mut views: Query<(&UnitView, &mut Transform)>) {
    // Какая часть тика прошла с последнего шага: от 0 до 1.
    // Больше 1 бывает на один кадр, когда на паузе нажата точка: тик уже
    // лежит в копилке времени, но шаг ещё не сделан. Тогда куб ждёт
    // в последней известной позиции, а не едет дальше неё.
    let fraction = fixed_time.overstep_fraction().min(1.0);

    for (view, mut transform) in &mut views {
        transform.translation = view.previous.lerp(view.current, fraction);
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
}
