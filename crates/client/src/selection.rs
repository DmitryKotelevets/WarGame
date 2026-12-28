//! Выделение юнитов игроком.
//!
//! Список выделенных юнитов лежит в ресурсе клиента `Selection`. В мир
//! симуляции и в его хеш выделение не входит: оно не влияет на игру,
//! пока игрок не отдал приказ (шаг 3.6).
//!
//! Погибших из списка убирает `forget_dead`.
//!
//! Здесь сам список, поиск куба под курсором и кольца под выделенными
//! кубами. Ввод мышью (клик и рамка) живёт в `selection_drag`.
//!
//! Куб под курсором ищется лучом из камеры, а не по точке на земле:
//! камера наклонена, и клик по верхней грани куба попадает в землю
//! за ним.
//!
//! Место куба берётся из его `Transform`, то есть оттуда, где он
//! нарисован между тиками, а не из позиции в симуляции: игрок кликает
//! по тому, что видит.
//!
//! Куб для луча это коробка `CUBE_SIZE` со сторонами вдоль осей мира,
//! одна для всех видов; поворот и наклон формы она не учитывает.
//! Цилиндр пехоты лежит в ней целиком. Корпус техники длиннее: клик
//! по самому носу или корме (0,3 м за коробкой) проходит мимо.
//! С моделями (веха 15) способ придётся менять.
//!
//! Выделенный юнит отмечен кольцом на земле. Оно нарисовано отладочными
//! линиями и лежит на рельефе (`ground_height::ring_on_ground`).

use bevy::prelude::*;
use bevy::shape::{Aabb3d, RayCast3d};
use sim::unit::UnitId;

use crate::ground_height::ring_on_ground;
use crate::simulation::SimWorld;
use crate::unit_view::{CUBE_SIZE, UnitView};

/// Радиус кольца выделения, метры. Чуть больше половины диагонали
/// основания куба (1,41 м), чтобы кольцо было видно вокруг него.
const RING_RADIUS: f32 = 1.6;

/// Цвет кольца: зелёный, привычный для «своих» в RTS.
const RING_COLOR: Color = Color::srgb(0.2, 1.0, 0.3);

/// Выделенные юниты. Клик кладёт сюда ноль или один, рамка сколько
/// угодно.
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

/// Убирает из выделения погибших. Работает в `FixedUpdate` сразу после
/// шага мира, чтобы ни одна система кадра их уже не увидела.
pub fn forget_dead(sim_world: Res<SimWorld>, mut selection: ResMut<Selection>) {
    let units = &sim_world.world.units;
    selection.units.retain(|id| units.get(*id).is_some());
}

/// Рисует кольцо на земле под каждым выделенным кубом. Работает каждый
/// кадр после `unit_view::interpolate`, чтобы кольцо не отставало от куба.
pub fn draw_rings(
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
    views: Query<(&UnitView, &Transform)>,
    mut gizmos: Gizmos,
) {
    for (view, transform) in &views {
        if !selection.units.contains(&view.id) {
            continue;
        }
        // Кольцо вокруг того места, где куб нарисован. Высота центра
        // не важна: каждая точка кольца берёт высоту земли под собой.
        let ring = ring_on_ground(&sim_world.world.map, transform.translation, RING_RADIUS);
        // `linestrip` соединяет точки отрезками по порядку.
        gizmos.linestrip(ring, RING_COLOR);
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
    fn the_dead_leave_the_selection_and_the_living_keep_their_order() {
        let mut world = sim::world::World::new(1, sim::map::Map::new(8, 8));
        let at = sim::vec2::Vec2Fixed::from_ints(4, 4);
        let ids = [
            world.units.spawn(at),
            world.units.spawn(at),
            world.units.spawn(at),
        ];
        sim::damage::apply_damage(&mut world, ids[1], 1000);
        world.step();
        // Ячейку погибшего занял новый юнит: выделенным он не становится.
        assert_eq!(world.units.spawn(at).index, ids[1].index);

        let mut app = App::new();
        app.insert_resource(SimWorld { world })
            .insert_resource(Selection {
                units: vec![ids[2], ids[1], ids[0]],
            })
            .add_systems(Update, forget_dead);
        app.update();
        let selection = app.world().resource::<Selection>();
        assert_eq!(selection.units, vec![ids[2], ids[0]]);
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
}
