//! Выделение юнитов игроком.
//!
//! Список выделенных юнитов лежит в ресурсе клиента `Selection`. В мир
//! симуляции и в его хеш выделение не входит: оно не влияет на игру,
//! пока игрок не отдал приказ (шаг 3.6).
//!
//! Левый клик по кубу выделяет его юнит, клик мимо кубов снимает
//! выделение. Куб ищется лучом из камеры через курсор, а не по точке
//! на земле: камера наклонена, и клик по верхней грани куба попадает
//! в землю за ним. Луч берётся готовым из `CursorGround`.
//!
//! Место куба берётся из его `Transform`, то есть оттуда, где он
//! нарисован между тиками, а не из позиции в симуляции: игрок кликает
//! по тому, что видит.
//!
//! Куб для луча это коробка со сторонами вдоль осей мира. Пока кубы
//! не поворачиваются, она совпадает с кубом. С поворотом юнитов (6.5)
//! и моделями (веха 15) способ придётся менять.
//!
//! Выделенный юнит отмечен кольцом на земле. Оно нарисовано отладочными
//! линиями, как кружок под курсором.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use bevy::shape::{Aabb3d, RayCast3d};
use sim::unit::UnitId;

use crate::cursor::CursorGround;
use crate::unit_view::{CUBE_SIZE, UnitView};

/// Радиус кольца выделения, метры. Чуть больше половины диагонали
/// основания куба (1,41 м), чтобы кольцо было видно вокруг него.
const RING_RADIUS: f32 = 1.6;

/// Кольцо приподнято над землёй (метры): линия точно в плоскости земли
/// мерцала бы, споря с ней за пиксели.
const RING_LIFT: f32 = 0.05;

/// Цвет кольца: зелёный, привычный для «своих» в RTS.
const RING_COLOR: Color = Color::srgb(0.2, 1.0, 0.3);

/// Выделенные юниты. Список, а не один юнит: рамка (шаг 3.5) положит
/// сюда несколько. Клик кладёт ноль или один.
#[derive(Resource, Default)]
pub struct Selection {
    pub units: Vec<UnitId>,
}

/// Какой куб луч встречает первым. `cubes` это пары «юнит и центр его
/// куба». Из нескольких кубов на луче выбирается ближайший к началу
/// луча, то есть к камере: его игрок и видит.
pub fn unit_under_ray(ray: Ray3d, cubes: &[(UnitId, Vec3)]) -> Option<UnitId> {
    // Луч без ограничения длины.
    let ray_cast = RayCast3d::from_ray(ray, f32::MAX);
    let half_size = Vec3::splat(CUBE_SIZE / 2.0);

    // Ближайший найденный куб и расстояние до него вдоль луча.
    let mut nearest: Option<(UnitId, f32)> = None;
    for &(id, centre) in cubes {
        let cube_box = Aabb3d::new(centre, half_size);
        let distance = match ray_cast.aabb_intersection_at(&cube_box) {
            Some(distance) => distance,
            // Луч прошёл мимо этого куба.
            None => continue,
        };
        let is_nearer = match nearest {
            Some((_, nearest_distance)) => distance < nearest_distance,
            None => true,
        };
        if is_nearer {
            nearest = Some((id, distance));
        }
    }

    // Расстояние больше не нужно: наружу идёт только юнит.
    nearest.map(|(id, _)| id)
}

/// Левый клик: выделяет юнит под курсором или снимает выделение.
/// Работает каждый кадр после `cursor::track`.
///
/// Срабатывает по нажатию кнопки. В шаге 3.5 нажатие начнёт рамку,
/// а кликом станет отпускание без сдвига.
pub fn click(
    buttons: Res<ButtonInput<MouseButton>>,
    cursor_ground: Res<CursorGround>,
    views: Query<(&UnitView, &Transform)>,
    mut selection: ResMut<Selection>,
) {
    if !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    let ray = match cursor_ground.ray {
        Some(ray) => ray,
        // Луча нет: курсор вне окна или камера ещё не готова. Кликнуть
        // по сцене в такой момент нельзя, выделение не трогаем.
        None => return,
    };

    let mut cubes: Vec<(UnitId, Vec3)> = Vec::new();
    for (view, transform) in &views {
        cubes.push((view.id, transform.translation));
    }

    selection.units.clear();
    // Клик мимо кубов оставляет список пустым: выделение снято.
    if let Some(id) = unit_under_ray(ray, &cubes) {
        selection.units.push(id);
    }
}

/// Рисует кольцо на земле под каждым выделенным кубом. Работает каждый
/// кадр после `unit_view::interpolate`, чтобы кольцо не отставало от куба.
pub fn draw_rings(
    selection: Res<Selection>,
    views: Query<(&UnitView, &Transform)>,
    mut gizmos: Gizmos,
) {
    // Круг по умолчанию стоит вертикально. Поворот на четверть оборота
    // вокруг X кладёт его на землю.
    let flat = Quat::from_rotation_x(FRAC_PI_2);

    for (view, transform) in &views {
        if !selection.units.contains(&view.id) {
            continue;
        }
        let centre = transform.translation;
        let position = Vec3::new(centre.x, RING_LIFT, centre.z);
        gizmos.circle(Isometry3d::new(position, flat), RING_RADIUS, RING_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(index: u32) -> UnitId {
        UnitId {
            index,
            generation: 0,
        }
    }

    /// Центр куба, стоящего на земле в точке (x, z).
    fn cube_at(x: f32, z: f32) -> Vec3 {
        Vec3::new(x, CUBE_SIZE / 2.0, z)
    }

    /// Луч сверху вниз над точкой (x, z).
    fn ray_down_at(x: f32, z: f32) -> Ray3d {
        Ray3d::new(Vec3::new(x, 50.0, z), Dir3::NEG_Y)
    }

    #[test]
    fn ray_into_a_cube_finds_its_unit() {
        let cubes = [(unit(7), cube_at(3.0, -4.0))];
        assert_eq!(
            unit_under_ray(ray_down_at(3.0, -4.0), &cubes),
            Some(unit(7))
        );
        // Ближе к краю, но ещё внутри: половина стороны это 1 м.
        assert_eq!(
            unit_under_ray(ray_down_at(3.9, -4.9), &cubes),
            Some(unit(7))
        );
    }

    #[test]
    fn ray_past_a_cube_finds_nothing() {
        let cubes = [(unit(7), cube_at(3.0, -4.0))];
        assert_eq!(unit_under_ray(ray_down_at(4.1, -4.0), &cubes), None);
        assert_eq!(unit_under_ray(ray_down_at(3.0, -2.9), &cubes), None);
        assert_eq!(unit_under_ray(ray_down_at(3.0, -4.0), &[]), None);
    }

    #[test]
    fn cube_behind_the_ray_origin_is_not_found() {
        // Луч начинается под кубом и идёт вниз: куб остался позади.
        let cubes = [(unit(7), Vec3::new(0.0, 100.0, 0.0))];
        assert_eq!(unit_under_ray(ray_down_at(0.0, 0.0), &cubes), None);
    }

    #[test]
    fn of_two_cubes_on_the_ray_the_nearer_one_wins() {
        // Луч вдоль оси X на высоте центра кубов.
        let ray = Ray3d::new(Vec3::new(-10.0, 1.0, 0.0), Dir3::X);
        let near = (unit(1), cube_at(0.0, 0.0));
        let far = (unit(2), cube_at(5.0, 0.0));
        assert_eq!(unit_under_ray(ray, &[near, far]), Some(unit(1)));
        assert_eq!(unit_under_ray(ray, &[far, near]), Some(unit(1)));
    }

    #[test]
    fn slanted_ray_through_the_top_face_finds_the_cube() {
        // Под 45 градусов: входит в верхнюю грань в (0.5, 2, 0),
        // а в землю попадает в (2.5, 0, 0), за пределами основания куба.
        let direction = Dir3::new(Vec3::new(1.0, -1.0, 0.0)).expect("не ноль");
        let ray = Ray3d::new(Vec3::new(-9.5, 12.0, 0.0), direction);
        let cubes = [(unit(7), cube_at(0.0, 0.0))];
        assert_eq!(unit_under_ray(ray, &cubes), Some(unit(7)));
    }

    /// Приложение Bevy без окна: один куб в начале координат и система
    /// `click`. Луч под курсором тест задаёт сам.
    fn test_app(ray: Option<Ray3d>) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<Selection>()
            .insert_resource(CursorGround { ray, point: None })
            .add_systems(Update, click);
        let centre = cube_at(0.0, 0.0);
        app.world_mut().spawn((
            UnitView {
                id: unit(7),
                previous: centre,
                current: centre,
            },
            Transform::from_translation(centre),
        ));
        app
    }

    /// Кадр, в котором нажата кнопка мыши. Возвращает выделение после него.
    fn frame_with_button(app: &mut App, button: MouseButton) -> Vec<UnitId> {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
        app.update();
        // Плагина ввода в тесте нет, поэтому отметку «только что нажата»
        // снимаем сами, как он делает в конце каждого кадра.
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
        selected(app)
    }

    fn selected(app: &App) -> Vec<UnitId> {
        app.world().resource::<Selection>().units.clone()
    }

    fn select(app: &mut App, units: Vec<UnitId>) {
        app.world_mut().resource_mut::<Selection>().units = units;
    }

    #[test]
    fn left_click_on_a_cube_selects_its_unit() {
        let mut app = test_app(Some(ray_down_at(0.0, 0.0)));
        // Прежнее выделение заменяется, а не дополняется.
        select(&mut app, vec![unit(3)]);
        let units = frame_with_button(&mut app, MouseButton::Left);
        assert_eq!(units, vec![unit(7)]);
    }

    #[test]
    fn left_click_past_the_cubes_clears_the_selection() {
        let mut app = test_app(Some(ray_down_at(10.0, 0.0)));
        select(&mut app, vec![unit(7)]);
        let units = frame_with_button(&mut app, MouseButton::Left);
        assert_eq!(units, vec![]);
    }

    #[test]
    fn without_a_click_the_selection_stays() {
        let mut app = test_app(Some(ray_down_at(10.0, 0.0)));
        select(&mut app, vec![unit(7)]);
        app.update();
        assert_eq!(selected(&app), vec![unit(7)]);
    }

    #[test]
    fn right_click_does_not_touch_the_selection() {
        let mut app = test_app(Some(ray_down_at(10.0, 0.0)));
        select(&mut app, vec![unit(7)]);
        let units = frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(units, vec![unit(7)]);
    }

    #[test]
    fn click_without_a_ray_does_not_touch_the_selection() {
        let mut app = test_app(None);
        select(&mut app, vec![unit(7)]);
        let units = frame_with_button(&mut app, MouseButton::Left);
        assert_eq!(units, vec![unit(7)]);
    }
}
