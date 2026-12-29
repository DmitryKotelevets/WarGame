//! Остовы подбитой техники на экране.
//!
//! Остов рисуется тем же корпусом, что и машина, но тёмным и без «носа».
//! Стоит он в центре своей клетки, а не там, где машина погибла: клетка
//! непроходима целиком, и на экране должно быть видно ровно то, что
//! мешает проехать. Сдвиг не больше полутора метров, и его прикрывает
//! вспышка гибели.
//!
//! Остов в мире лежит ограниченное время, поэтому каждая форма помнит
//! свой остов: форма без остова удаляется, остов без формы её получает.
//! Исчезает остов сразу, без анимации.

use bevy::prelude::*;
use sim::wreck::Wreck;

use crate::simulation::SimWorld;
use crate::unit_pose::hull_pose;
use crate::unit_shapes::UnitShapes;

/// Форма остова на экране и сам остов, который она показывает.
#[derive(Component)]
pub struct WreckView(pub Wreck);

/// Приводит формы остовов в соответствие с миром. Работает в `FixedUpdate`
/// после шага мира: остов появляется в том же тике, в котором исчезает
/// форма машины.
pub fn sync_wrecks(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    shapes: Res<UnitShapes>,
    views: Query<(Entity, &WreckView)>,
) {
    let world = &sim_world.world;
    for (entity, view) in &views {
        if !world.wrecks.contains(&view.0) {
            commands.entity(entity).despawn();
        }
    }
    for wreck in &world.wrecks {
        if views.iter().any(|(_, view)| view.0 == *wreck) {
            continue;
        }
        let pose = hull_pose(&world.map, world.map.cell_center(wreck.cell), wreck.heading);
        commands.spawn((
            WreckView(*wreck),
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
            .add_systems(FixedUpdate, (advance, remove_dead, sync_wrecks).chain());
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

    #[test]
    fn wreck_leaves_the_screen_on_the_tick_it_disappears() {
        let mut world = sim::world::World::new(1, Map::new(16, 16));
        world.game_data.wreck_ticks = 5;
        let place = Vec2Fixed::from_ints(4, 4);
        let first = world.create_unit(place, UnitKind::Vehicle, Side::First);
        let place = Vec2Fixed::from_ints(20, 20);
        let second = world.create_unit(place, UnitKind::Vehicle, Side::First);
        let mut app = test_app(world);
        kill(&mut app, first);
        app.update();
        app.update();
        kill(&mut app, second);
        let mut counts = Vec::new();
        for _ in 0..7 {
            app.update();
            let shown = wreck_places(&mut app);
            let world = &app.world().resource::<SimWorld>().world;
            assert_eq!(shown.len(), world.wrecks.len());
            counts.push(shown.len());
            if shown.len() == 1 {
                // Первым ушёл первый: остался остов клетки (10, 10).
                assert_eq!((shown[0].x, shown[0].z), (21.0, -21.0));
            }
        }
        assert_eq!(counts, [2, 2, 2, 1, 1, 0, 0]);
    }
}
