//! Башня техники на экране: коробка со стволом поверх корпуса.
//!
//! Башня это дочерняя сущность корпуса: Bevy сам возит её с машиной
//! и наклоняет вместе с корпусом на склоне. Здесь считается только её
//! поворот вокруг вертикали корпуса.
//!
//! Симуляция хранит направление ствола в осях мира (`Unit::aim`),
//! а дочерней сущности нужен угол от корпуса. Поэтому из угла ствола
//! вычитается угол курса. На склоне ответ чуть неточен (угол измерен
//! на плоской карте, а башня крутится в плоскости корпуса), но для
//! картинки это незаметно.
//!
//! Как и форма юнита, башня помнит два поворота, прошлого тика
//! и последнего, и между тиками идёт плавно (`unit_view`).

use bevy::prelude::*;
use sim::unit::{Unit, UnitId};

use crate::simulation::SimWorld;
use crate::unit_pose::{VEHICLE_HEIGHT, heading_yaw, upright_rotation, vehicle_mesh_offset};

/// Башня, метры: длина и ширина (она квадратная) и высота. Вместе
/// с корпусом чуть ниже коробки `CUBE_SIZE`, по которой выделение ищет
/// юнит под курсором.
pub const TURRET_SIDE: f32 = 1.2;
pub const TURRET_HEIGHT: f32 = 0.75;

/// Ствол: длина от передней стенки башни и толщина.
pub const BARREL_LENGTH: f32 = 1.5;
pub const BARREL_THICKNESS: f32 = 0.2;

/// Ось ствола над низом башни. Выше «носа» корпуса
/// (`unit_pose::NOSE_HEIGHT`): ствол проходит над ним.
const BARREL_ABOVE_HULL: f32 = 0.62;

/// Башня юнита: её поворот от корпуса на прошлом тике и на последнем.
#[derive(Component)]
pub struct TurretView {
    pub id: UnitId,
    pub previous: Quat,
    pub current: Quat,
}

/// Поворот башни от корпуса.
pub fn turret_rotation(unit: &Unit) -> Quat {
    upright_rotation(heading_yaw(unit.aim) - heading_yaw(unit.heading))
}

/// Где центр башни относительно центра сущности корпуса: посередине
/// корпуса, на его верхней грани.
pub fn turret_offset() -> Vec3 {
    let hull_top = vehicle_mesh_offset().y + VEHICLE_HEIGHT / 2.0;
    Vec3::new(0.0, hull_top + TURRET_HEIGHT / 2.0, 0.0)
}

/// Где центр ствола относительно центра башни.
pub fn barrel_offset() -> Vec3 {
    Vec3::new(
        (TURRET_SIDE + BARREL_LENGTH) / 2.0,
        BARREL_ABOVE_HULL - TURRET_HEIGHT / 2.0,
        0.0,
    )
}

/// Запоминает повороты башен после шага симуляции. Работает
/// в `FixedUpdate` вместе с `unit_view::record_positions`.
pub fn record_turrets(sim_world: Res<SimWorld>, mut turrets: Query<&mut TurretView>) {
    for mut turret in &mut turrets {
        let unit = match sim_world.world.units.get(turret.id) {
            Some(unit) => unit,
            // Башня уходит с экрана вместе с формой погибшего.
            None => panic!("record_turrets: unit {:?} is gone", turret.id),
        };
        turret.previous = turret.current;
        turret.current = turret_rotation(unit);
    }
}

/// Каждый кадр ставит башню между поворотами прошлого и последнего тика.
pub fn interpolate_turrets(
    fixed_time: Res<Time<Fixed>>,
    mut turrets: Query<(&TurretView, &mut Transform)>,
) {
    // Больше 1 бывает на паузе, см. `unit_view::interpolate`.
    let fraction = fixed_time.overstep_fraction().min(1.0);
    for (turret, mut transform) in &mut turrets {
        transform.rotation = turret.previous.slerp(turret.current, fraction);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use crate::unit_pose::NOSE_HEIGHT;
    use crate::unit_view::{CUBE_SIZE, UnitView, interpolate, record_positions, setup};
    use bevy::time::TimeUpdateStrategy;
    use sim::command::Command;
    use sim::map::Map;
    use sim::unit::{Side, UnitKind};
    use sim::vec2::Vec2Fixed;
    use std::time::Duration;

    const TICK: Duration = Duration::from_millis(40);

    /// Машина смотрит на восток, враг ровно на севере, приказ атаковать.
    /// Рядом стоит пехотинец. Кадр равен половине тика.
    fn test_app() -> App {
        let mut world = sim::world::World::new(1, Map::new(32, 32));
        let vehicle =
            world.create_unit(Vec2Fixed::from_ints(20, 20), UnitKind::Vehicle, Side::First);
        let target = world.create_unit(
            Vec2Fixed::from_ints(20, 50),
            UnitKind::Infantry,
            Side::Second,
        );
        let attack = Command::Attack {
            units: vec![vehicle],
            target,
        };
        world.schedule_command(world.tick, attack);

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin))
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(TICK / 2))
            .insert_resource(SimWorld { world })
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(
                FixedUpdate,
                (advance, record_positions, record_turrets).chain(),
            )
            .add_systems(Update, (interpolate, interpolate_turrets));
        app.update();
        app
    }

    /// Куда ствол смотрит на экране, в осях мира Bevy.
    fn drawn_aim(app: &mut App) -> Vec3 {
        let mut query = app.world_mut().query::<(&TurretView, &GlobalTransform)>();
        let (_, transform) = query.single(app.world()).expect("башня одна");
        transform.rotation() * Vec3::X
    }

    #[test]
    fn only_vehicles_have_a_turret() {
        let mut app = test_app();
        let mut shapes = app.world_mut().query::<&UnitView>();
        assert_eq!(shapes.iter(app.world()).count(), 2);
        let mut turrets = app.world_mut().query::<&TurretView>();
        assert_eq!(turrets.iter(app.world()).count(), 1);
    }

    #[test]
    fn barrel_turns_to_the_target_smoothly_and_the_hull_stays() {
        let mut app = test_app();
        assert!(drawn_aim(&mut app).distance(Vec3::X) < 1e-4);
        // 11 кадров: пять с половиной тиков, башня посреди шага в 3°.
        // Рисуется она с опозданием на тик: 4 шага с половиной, 13,5°.
        for _ in 0..11 {
            app.update();
        }
        let angle = drawn_aim(&mut app).angle_between(Vec3::X).to_degrees();
        assert!((angle - 13.5).abs() < 0.1, "{angle}");

        // 31 тик: башня дошла, а снаряд до цели ещё не долетел.
        for _ in 0..52 {
            app.update();
        }
        // Север симуляции это -Z Bevy. Корпус смотрит на восток.
        assert!(drawn_aim(&mut app).distance(Vec3::NEG_Z) < 1e-3);
        let mut hulls = app.world_mut().query::<(&UnitView, &Transform)>();
        for (view, transform) in hulls.iter(app.world()) {
            // Юнит 1 это пехотинец: он повернулся к машине весь.
            if view.id.index == 0 {
                assert_eq!(transform.rotation * Vec3::X, Vec3::X);
            }
        }
    }

    #[test]
    fn turret_fits_the_selection_box_and_the_barrel_clears_the_nose() {
        assert!(turret_offset().y + TURRET_HEIGHT / 2.0 <= CUBE_SIZE / 2.0);
        // Здесь одни константы, и проверяет их уже компилятор.
        const { assert!(BARREL_ABOVE_HULL - BARREL_THICKNESS / 2.0 > NOSE_HEIGHT) };
        // Ствол выходит из башни, а не висит над ней.
        const { assert!(BARREL_ABOVE_HULL + BARREL_THICKNESS / 2.0 <= TURRET_HEIGHT) };
    }
}
