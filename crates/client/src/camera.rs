//! Камера: её состояние, создание и расстановка в сцене.
//!
//! Камера описывается тремя числами в `CameraRig`: точкой на земле,
//! на которую она смотрит (фокус), расстоянием до неё и углом поворота
//! вокруг вертикали. Наклон постоянный. Двигать саму камеру было бы
//! короче, но зум и поворот идут вокруг точки на земле, и границы карты
//! естественно задавать для неё же, а не для точки в воздухе.
//!
//! Ввод меняет только `CameraRig`: панорама в модуле `camera_pan`, зум
//! и поворот в `camera_orbit`. `Transform` камеры ставит одна система
//! `place` в этом файле, после них. Так положение камеры считается
//! в одном месте и не может разойтись с её состоянием.
//!
//! Камера живёт по реальному времени (`Time<Real>`): она работает
//! на паузе симуляции и не ускоряется вместе с ней.

use bevy::prelude::*;

use crate::terrain::GroundRect;

/// При запуске камера стоит на этой высоте над фокусом (метры)...
const CAMERA_HEIGHT: f32 = 40.0;

/// ...и отодвинута от него на это расстояние по Z (метры).
/// 40 вверх и 28 назад дают угол примерно 55 градусов к земле,
/// привычный для RTS.
const CAMERA_BACK: f32 = 28.0;

/// Состояние камеры. Меняется вводом, читается системой `place`.
#[derive(Component)]
pub struct CameraRig {
    /// Точка на земле, на которую смотрит камера. Высота (Y) всегда 0:
    /// рельеф пока только рисуется, фокус по нему не поднимается.
    pub focus: Vec3,
    /// Во сколько раз камера дальше от фокуса, чем при запуске.
    /// Множитель, а не метры: при 1 камера стоит ровно там же, где
    /// стояла до появления зума, и наклон при зуме не меняется.
    pub distance: f32,
    /// Поворот вокруг вертикали в радианах, от 0 до полного оборота.
    /// При взгляде сверху положительный угол увозит камеру против
    /// часовой стрелки.
    pub yaw: f32,
}

/// Камера без зума и поворота, смотрит в начало координат. В игре
/// сразу после создания её переводит на центр карты `look_at_map`.
pub fn start_rig() -> CameraRig {
    CameraRig {
        focus: Vec3::ZERO,
        distance: 1.0,
        yaw: 0.0,
    }
}

/// Смещение камеры от фокуса.
pub fn camera_offset(distance: f32, yaw: f32) -> Vec3 {
    let start_offset = Vec3::new(0.0, CAMERA_HEIGHT, CAMERA_BACK);
    // `Quat` это поворот в пространстве; умножение на вектор
    // поворачивает вектор. Здесь поворот вокруг оси Y, вертикали.
    Quat::from_rotation_y(yaw) * (start_offset * distance)
}

/// Положение и поворот камеры для этого состояния: стоит на смещении
/// от фокуса и смотрит на него.
pub fn camera_transform(rig: &CameraRig) -> Transform {
    let position = rig.focus + camera_offset(rig.distance, rig.yaw);
    Transform::from_translation(position).looking_at(rig.focus, Vec3::Y)
}

/// Создаёт камеру. Выполняется один раз при запуске.
pub fn setup(mut commands: Commands) {
    let rig = start_rig();
    commands.spawn((Camera3d::default(), camera_transform(&rig), rig));
}

/// Переводит фокус камеры на центр карты. Выполняется один раз при
/// запуске, сразу после `setup`.
///
/// Отдельная система, а не часть `setup`: начало координат это угол
/// карты, а не её центр, и размеры карты знает только ресурс
/// `GroundRect`.
pub fn look_at_map(ground: Res<GroundRect>, mut rigs: Query<&mut CameraRig>) {
    let mut rig = rigs
        .single_mut()
        .expect("look_at_map: there must be exactly one camera");
    rig.focus = crate::terrain::center(&ground);
}

/// Ставит камеру по её состоянию. Работает каждый кадр, после систем
/// ввода, которые это состояние меняют.
pub fn place(mut cameras: Query<(&CameraRig, &mut Transform)>) {
    let (rig, mut transform) = cameras
        .single_mut()
        .expect("place: there must be exactly one camera");
    *transform = camera_transform(rig);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    /// Сравнение с допуском: синус и косинус угла в `f32` не точны.
    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn start_camera_stands_where_it_stood_before_zoom_existed() {
        let transform = camera_transform(&start_rig());
        // Точное сравнение: поворот на угол 0 не меняет числа.
        assert_eq!(transform.translation, Vec3::new(0.0, 40.0, 28.0));
    }

    #[test]
    fn at_startup_the_camera_looks_at_the_centre_of_the_map() {
        let mut app = App::new();
        app.insert_resource(GroundRect {
            width: 64.0,
            depth: 40.0,
        })
        .add_systems(Startup, (setup, look_at_map).chain())
        .add_systems(Update, place);
        app.update();

        let mut query = app.world_mut().query::<(&CameraRig, &Transform)>();
        let (rig, transform) = query.single(app.world()).expect("камера одна");
        assert_eq!(rig.focus, Vec3::new(32.0, 0.0, -20.0));
        // Камера стоит на том же смещении от фокуса, что и раньше.
        assert_eq!(transform.translation, Vec3::new(32.0, 40.0, 8.0));
    }

    #[test]
    fn distance_scales_the_offset() {
        assert_eq!(camera_offset(2.0, 0.0), Vec3::new(0.0, 80.0, 56.0));
        assert_eq!(camera_offset(0.5, 0.0), Vec3::new(0.0, 20.0, 14.0));
    }

    #[test]
    fn quarter_turn_moves_the_camera_from_z_to_x() {
        let offset = camera_offset(1.0, FRAC_PI_2);
        assert!(close(offset, Vec3::new(28.0, 40.0, 0.0)), "{offset}");
    }

    #[test]
    fn turning_keeps_height_and_distance() {
        let start = camera_offset(1.0, 0.0);
        for yaw in [0.3, 1.0, 2.5, 4.0, 6.0] {
            let offset = camera_offset(1.0, yaw);
            assert!((offset.y - start.y).abs() < 1e-4);
            assert!((offset.length() - start.length()).abs() < 1e-4);
        }
    }

    #[test]
    fn camera_always_looks_at_the_focus() {
        let rig = CameraRig {
            focus: Vec3::new(7.0, 0.0, -3.0),
            distance: 1.5,
            yaw: 2.0,
        };
        let transform = camera_transform(&rig);
        // `forward` это направление взгляда. Оно должно совпадать
        // с направлением от камеры к фокусу.
        let to_focus = (rig.focus - transform.translation).normalize();
        assert!(close(transform.forward().as_vec3(), to_focus));
    }
}
