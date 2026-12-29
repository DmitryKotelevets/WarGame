//! Остовы подбитой техники на экране.
//!
//! Остов рисуется тем же корпусом, что и машина, но тёмным и без «носа».
//! Стоит он в центре своей клетки, а не там, где машина погибла: клетка
//! непроходима целиком, и на экране должно быть видно ровно то, что
//! мешает проехать. Сдвиг не больше полутора метров, и его прикрывает
//! вспышка гибели.
//!
//! Список остовов в мире только растёт, поэтому сверять его с экраном
//! поштучно не нужно: новые это те, что идут после уже нарисованных.

use bevy::prelude::*;

use crate::simulation::SimWorld;
use crate::unit_pose::hull_pose;
use crate::unit_shapes::UnitShapes;

/// Метка на форме остова.
#[derive(Component)]
pub struct WreckView;

/// Создаёт формы новым остовам. Работает в `FixedUpdate` после шага мира:
/// остов появляется в том же тике, в котором исчезает форма машины.
pub fn add_new_wrecks(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    shapes: Res<UnitShapes>,
    views: Query<&WreckView>,
) {
    let world = &sim_world.world;
    let shown = views.iter().count();
    // `skip` пропускает первые `shown` остовов: они уже на экране.
    for wreck in world.wrecks.iter().skip(shown) {
        let pose = hull_pose(&world.map, world.map.cell_center(wreck.cell), wreck.heading);
        commands.spawn((
            WreckView,
            Mesh3d(shapes.vehicle_mesh.clone()),
            MeshMaterial3d(shapes.wreck_material.clone()),
            Transform::from_translation(pose.centre).with_rotation(pose.rotation),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use crate::unit_shapes::remove_dead;
    use crate::unit_view::{UnitView, setup};
    use bevy::time::TimeUpdateStrategy;
    use sim::map::Map;
    use sim::unit::{Side, UnitId, UnitKind};
    use sim::vec2::Vec2Fixed;
    use std::time::Duration;

    const TICK: Duration = Duration::from_millis(40);

    fn test_app(world: sim::world::World) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(TICK))
            .insert_resource(SimWorld { world })
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(FixedUpdate, (advance, remove_dead, add_new_wrecks).chain());
        app.update();
        app
    }

    fn kill(app: &mut App, id: UnitId) {
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim::damage::apply_damage(&mut sim_world.world, id, u32::MAX);
    }

    fn wreck_places(app: &mut App) -> Vec<Vec3> {
        let mut query = app
            .world_mut()
            .query_filtered::<&Transform, With<WreckView>>();
        query
            .iter(app.world())
            .map(|place| place.translation)
            .collect()
    }

    #[test]
    fn wreck_replaces_the_vehicle_on_the_same_tick_and_stays_one() {
        let mut world = sim::world::World::new(1, Map::new(16, 16));
        let place = Vec2Fixed::from_ints(4, 4);
        let tank = world.create_unit(place, UnitKind::Vehicle, Side::First);
        let place = Vec2Fixed::from_ints(20, 20);
        let other = world.create_unit(place, UnitKind::Vehicle, Side::Second);
        let place = Vec2Fixed::from_ints(20, 4);
        let soldier = world.create_unit(place, UnitKind::Infantry, Side::First);
        let mut app = test_app(world);
        assert!(wreck_places(&mut app).is_empty());

        kill(&mut app, tank);
        kill(&mut app, soldier);
        app.update();
        // Машина стояла в углу клетки (2, 2), остов встал в её центр:
        // точка (5, 5), в осях Bevy z с обратным знаком.
        let places = wreck_places(&mut app);
        assert_eq!(places.len(), 1);
        assert_eq!((places[0].x, places[0].z), (5.0, -5.0));
        let mut units = app.world_mut().query::<&UnitView>();
        assert_eq!(units.iter(app.world()).count(), 1);

        for _ in 0..5 {
            app.update();
        }
        assert_eq!(wreck_places(&mut app).len(), 1);

        kill(&mut app, other);
        app.update();
        assert_eq!(wreck_places(&mut app).len(), 2);
    }
}
