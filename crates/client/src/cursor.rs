//! Точка на земле под курсором.
//!
//! Каждый кадр из камеры через курсор пускается луч и ищется место, где
//! он пересекает землю. Результат лежит в ресурсе `CursorGround`: и сам
//! луч, и точка на земле. Выделение, приказ и маркер приказа (шаги
//! 3.4-3.7) читают этот ресурс и сами лучей не пускают: расчёт живёт
//! в одном месте. Точка нужна приказу и маркеру, луч нужен выделению:
//! куб выше земли, и клик по его верхней грани попадает в землю за ним.
//!
//! Точка ищется на рельефе карты (`ground_height::ray_ground_point`).
//! `ground_point` в этом файле это пересечение с плоскостью высоты 0:
//! ниже неё земли нет, и поиск по рельефу заканчивается на ней.
//!
//! Луч строится по `Transform` камеры, а не по `GlobalTransform`, как
//! в примерах Bevy. `GlobalTransform` обновляется в конце кадра, и пока
//! камера движется, точка отставала бы от курсора на кадр. У камеры нет
//! родителя, поэтому её `Transform` и есть положение в мире.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::camera::CameraRig;
use crate::ground_height::{GroundTop, ray_ground_point};
use crate::simulation::SimWorld;

/// Что находится под курсором, в координатах Bevy.
#[derive(Resource, Default)]
pub struct CursorGround {
    /// Место курсора в логических пикселях окна. `None`, если курсора
    /// нет в окне.
    pub screen: Option<Vec2>,
    /// Луч из камеры через курсор. `None`, если курсора нет в окне
    /// или камера ещё не готова.
    pub ray: Option<Ray3d>,
    /// Точка, где этот луч пересекает землю. `None`, если луча нет
    /// или он в землю не попадает.
    pub point: Option<Vec3>,
}

/// Где луч пересекает плоскость высоты 0. Луч, идущий вверх или вдоль
/// плоскости, её не пересекает: `None`.
pub fn ground_point(ray: Ray3d) -> Option<Vec3> {
    // Плоскость задаётся точкой на ней и направлением «вверх от неё».
    let ground = InfinitePlane3d::new(Vec3::Y);
    ray.plane_intersection_point(Vec3::ZERO, ground)
}

/// Луч из камеры через точку окна `cursor` (логические пиксели от
/// левого верхнего угла).
pub fn cursor_ray(camera: &Camera, camera_transform: &Transform, cursor: Vec2) -> Option<Ray3d> {
    let global_transform = GlobalTransform::from(*camera_transform);
    // Луч построить нельзя в первых кадрах, пока Bevy ещё не знает
    // размер области вывода камеры. Луча под курсором в этот момент
    // просто нет; это не ошибка, которую стоит прятать или от которой
    // стоит падать. `ok()` превращает `Err` в `None`.
    camera.viewport_to_world(&global_transform, cursor).ok()
}

/// Точка Bevy в осях симуляции: (x, высота, z) это (x, -z), решение
/// № 31. Только для показа игроку: в симуляцию это число не идёт.
pub fn sim_xy(point: Vec3) -> Vec2 {
    Vec2::new(point.x, -point.z)
}

/// Обновляет `CursorGround`. Работает каждый кадр после расстановки
/// камеры, чтобы луч шёл из её нового положения.
pub fn track(
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &Transform), With<CameraRig>>,
    sim_world: Res<SimWorld>,
    ground_top: Res<GroundTop>,
    mut cursor_ground: ResMut<CursorGround>,
) {
    let cursor = match windows.single() {
        Ok(window) => window.cursor_position(),
        // Главного окна нет: его уже закрыли, идёт последний кадр
        // (или это тест без окна).
        Err(_) => None,
    };
    let (camera, camera_transform) = cameras
        .single()
        .expect("track: there must be exactly one camera");

    cursor_ground.screen = cursor;
    cursor_ground.ray = match cursor {
        Some(cursor) => cursor_ray(camera, camera_transform, cursor),
        None => None,
    };
    cursor_ground.point = match cursor_ground.ray {
        Some(ray) => ray_ground_point(&sim_world.world.map, *ground_top, ray),
        None => None,
    };
}

// Модуль тестов открыт для соседей: камерой «как в окне 800 на 600»
// пользуются и тесты `selection_drag`.
#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::camera::{camera_transform, setup, start_rig};
    use crate::ground_height::ground_top;
    use bevy::camera::{CameraProjection, ComputedCameraValues, RenderTargetInfo};

    /// Сравнение с допуском в сантиметр: проекция и обратная матрица
    /// в `f32` не точны.
    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 0.01
    }

    #[test]
    fn ray_straight_down_hits_the_ground_below() {
        let ray = Ray3d::new(Vec3::new(0.0, 10.0, 0.0), Dir3::NEG_Y);
        assert_eq!(ground_point(ray), Some(Vec3::ZERO));
    }

    #[test]
    fn slanted_ray_hits_the_ground_further_away() {
        // Под 45 градусов: на 10 м вниз приходится 10 м вбок.
        let direction = Dir3::new(Vec3::new(1.0, -1.0, 0.0)).expect("не ноль");
        let ray = Ray3d::new(Vec3::new(0.0, 10.0, 0.0), direction);
        let point = ground_point(ray).expect("луч идёт вниз");
        assert!(close(point, Vec3::new(10.0, 0.0, 0.0)), "{point}");
    }

    #[test]
    fn ray_up_or_along_the_ground_misses_it() {
        let up = Ray3d::new(Vec3::new(0.0, 10.0, 0.0), Dir3::Y);
        assert_eq!(ground_point(up), None);

        let along = Ray3d::new(Vec3::new(0.0, 10.0, 0.0), Dir3::X);
        assert_eq!(ground_point(along), None);
    }

    #[test]
    fn sim_y_is_minus_bevy_z() {
        assert_eq!(sim_xy(Vec3::new(3.0, 0.0, -4.0)), Vec2::new(3.0, 4.0));
    }

    /// Точка на земле под точкой окна `cursor`: луч и его пересечение
    /// с землёй, как их по очереди считает `track`.
    fn cursor_ground_point(
        camera: &Camera,
        camera_transform: &Transform,
        cursor: Vec2,
    ) -> Option<Vec3> {
        match cursor_ray(camera, camera_transform, cursor) {
            Some(ray) => ground_point(ray),
            None => None,
        }
    }

    /// Размер окна в тестах.
    pub const WINDOW: Vec2 = Vec2::new(800.0, 600.0);

    /// Камера, как после первого кадра в окне 800 на 600. Матрицу
    /// проекции и размер области вывода в настоящем клиенте заполняет
    /// Bevy; без рендера тест делает это сам.
    pub fn camera_for_an_800_by_600_window() -> Camera {
        let projection = PerspectiveProjection {
            aspect_ratio: WINDOW.x / WINDOW.y,
            ..default()
        };
        Camera {
            computed: ComputedCameraValues {
                clip_from_view: projection.get_clip_from_view(),
                target_info: Some(RenderTargetInfo {
                    physical_size: UVec2::new(800, 600),
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        }
    }

    #[test]
    fn centre_of_the_window_is_the_camera_focus() {
        let camera = camera_for_an_800_by_600_window();
        let rigs = [
            start_rig(),
            // После панорамы, зума и поворота.
            CameraRig {
                focus: Vec3::new(7.0, 0.0, -3.0),
                distance: 1.5,
                yaw: 2.0,
            },
            CameraRig {
                focus: Vec3::new(-20.0, 0.0, 12.0),
                distance: 0.4,
                yaw: 5.0,
            },
        ];
        for rig in rigs {
            let transform = camera_transform(&rig);
            let point = cursor_ground_point(&camera, &transform, WINDOW / 2.0)
                .expect("камера смотрит на землю");
            assert!(close(point, rig.focus), "{point} вместо {}", rig.focus);
        }
    }

    #[test]
    fn right_on_the_screen_is_plus_x_and_up_is_further_away() {
        let camera = camera_for_an_800_by_600_window();
        let transform = camera_transform(&start_rig());
        let at = |x: f32, y: f32| {
            cursor_ground_point(&camera, &transform, Vec2::new(x, y))
                .expect("камера смотрит на землю")
        };

        let centre = at(400.0, 300.0);
        // Правее по экрану: больше x, та же глубина.
        let right = at(600.0, 300.0);
        assert!(right.x > centre.x + 1.0, "{right}");
        assert!((right.z - centre.z).abs() < 0.01, "{right}");

        // Выше по экрану (меньше Y курсора): дальше от камеры, то есть
        // меньше z в Bevy и больше y в симуляции.
        let up = at(400.0, 100.0);
        assert!(up.z < centre.z - 1.0, "{up}");
        assert!(sim_xy(up).y > sim_xy(centre).y + 1.0);

        // Точка всегда на земле.
        assert!(right.y.abs() < 0.01 && up.y.abs() < 0.01);
    }

    /// Мир с ровной картой и высота её верха (ноль): ресурсы, которые
    /// читает `track`. Нужны и тестам `selection_drag`.
    pub fn insert_flat_ground(app: &mut App) {
        let map = sim::map::Map::new(8, 8);
        app.insert_resource(ground_top(&map));
        app.insert_resource(SimWorld {
            world: sim::world::World::new(1, map),
        });
    }

    /// Приложение Bevy без окна и без рендера: камера и система `track`.
    fn test_app() -> App {
        let mut app = App::new();
        insert_flat_ground(&mut app);
        app.add_plugins(MinimalPlugins)
            .init_resource::<CursorGround>()
            .add_systems(Startup, setup)
            .add_systems(Update, track);
        app
    }

    fn tracked_point(app: &App) -> Option<Vec3> {
        app.world().resource::<CursorGround>().point
    }

    #[test]
    fn without_a_window_there_is_no_point() {
        let mut app = test_app();
        // Заведомо неверное значение: `track` обязан его стереть.
        app.world_mut().resource_mut::<CursorGround>().point = Some(Vec3::ONE);
        app.update();
        assert_eq!(tracked_point(&app), None);
    }

    #[test]
    fn cursor_outside_the_window_gives_no_point() {
        let mut app = test_app();
        // У нового окна курсора нет, пока система его не сообщит.
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.world_mut().resource_mut::<CursorGround>().point = Some(Vec3::ONE);
        app.update();
        assert_eq!(tracked_point(&app), None);
    }

    #[test]
    fn before_the_camera_is_ready_there_is_no_point() {
        let mut app = test_app();
        // Курсор в окне есть, но без рендера Bevy не посчитал область
        // вывода камеры: как в первых кадрах настоящего клиента.
        let mut window = Window::default();
        window.set_cursor_position(Some(Vec2::new(100.0, 100.0)));
        app.world_mut().spawn((window, PrimaryWindow));
        app.update();
        assert_eq!(tracked_point(&app), None);
    }

    #[test]
    fn with_a_ready_camera_both_the_ray_and_the_point_are_known() {
        let mut app = test_app();
        // Первый кадр создаёт камеру.
        app.update();

        // Заполняем то, что без рендера Bevy не посчитал.
        let mut cameras = app.world_mut().query::<&mut Camera>();
        let mut camera = cameras.single_mut(app.world_mut()).expect("камера одна");
        camera.computed = camera_for_an_800_by_600_window().computed;

        let mut window = Window::default();
        window.resolution.set(WINDOW.x, WINDOW.y);
        window.set_cursor_position(Some(WINDOW / 2.0));
        app.world_mut().spawn((window, PrimaryWindow));
        app.update();

        let cursor_ground = app.world().resource::<CursorGround>();
        let ray = cursor_ground.ray.expect("курсор в окне, камера готова");
        let point = cursor_ground.point.expect("камера смотрит на землю");
        // Центр окна это фокус камеры, и точка лежит на луче.
        assert!(close(point, start_rig().focus), "{point}");
        assert_eq!(ground_point(ray), Some(point));
    }

    #[test]
    fn cursor_outside_the_window_gives_no_ray() {
        let mut app = test_app();
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let stale = Ray3d::new(Vec3::ONE, Dir3::NEG_Y);
        app.world_mut().resource_mut::<CursorGround>().ray = Some(stale);
        app.update();
        assert!(app.world().resource::<CursorGround>().ray.is_none());
    }
}
