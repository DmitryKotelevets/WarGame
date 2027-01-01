//! Поза юнита на экране: где центр его формы и как она повёрнута.
//!
//! Пехота нарисована цилиндром и всегда стоит прямо: человек на склоне
//! не наклоняется. Виден только её поворот по курсу.
//!
//! Техника нарисована длинным низким корпусом, и корпус лежит на рельефе.
//! Наклон считается по высоте земли в четырёх точках: под носом, кормой
//! и двумя бортами. По нормали треугольника земли под центром было бы
//! короче, но нормаль на границе треугольников меняется скачком,
//! и корпус дёргался бы.
//!
//! Перёд любой формы это её ось +X: курс нового юнита (1, 0) даёт
//! поворот 0. Оси по решению № 31: точка симуляции (x, y) это точка Bevy
//! (x, высота, -y).
//!
//! Здесь только расчёты, без систем Bevy. Поза считается раз в тик
//! (`unit_view::record_positions`), между тиками `unit_view::interpolate`
//! плавно ведёт форму от прошлой позы к новой.
//!
//! Это только картинка: в симуляции юнит двумерен, наклон туда
//! не возвращается.

use bevy::prelude::*;
use sim::map::Map;
use sim::unit::{Unit, UnitKind};
use sim::vec2::Vec2Fixed;

use crate::ground_height::on_ground;
use crate::unit_view::{CUBE_SIZE, fixed_to_f32, standing_position, world_position};

/// Радиус цилиндра пехоты, метры. Равен радиусу юнита в симуляции
/// (`sim::unit::UNIT_RADIUS`): цилиндр показывает круг столкновений.
pub const INFANTRY_RADIUS: f32 = CUBE_SIZE / 2.0;

/// Высота цилиндра пехоты, метры. Цилиндр целиком лежит в коробке
/// `CUBE_SIZE`, по которой выделение ищет юнит под курсором.
pub const INFANTRY_HEIGHT: f32 = CUBE_SIZE;

/// Корпус техники, метры: длина вдоль курса, ширина и высота. Длиннее
/// двух радиусов юнита: вплотную нос к корме корпуса на картинке
/// перекрываются, пока радиус не зависит от вида (шаг 7.1).
pub const VEHICLE_LENGTH: f32 = 2.6;
pub const VEHICLE_WIDTH: f32 = 1.8;
pub const VEHICLE_HEIGHT: f32 = 1.2;

/// «Нос»: брусок сверху у переднего края формы. По нему видно, куда
/// юнит смотрит: цилиндр при повороте вокруг своей оси не меняется,
/// а у корпуса без него не отличить нос от кормы.
pub const NOSE_LENGTH: f32 = 0.6;
pub const NOSE_WIDTH: f32 = 0.6;
pub const NOSE_HEIGHT: f32 = 0.5;

/// Центр формы и её поворот, в координатах Bevy.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct UnitPose {
    pub centre: Vec3,
    pub rotation: Quat,
}

/// Угол курса в радианах: 0 это восток (ось x симуляции), четверть
/// оборота это север (ось y симуляции).
pub fn heading_yaw(heading: Vec2Fixed) -> f32 {
    // `atan2(y, x)` даёт угол вектора (x, y) от оси x, от -π до π.
    fixed_to_f32(heading.y).atan2(fixed_to_f32(heading.x))
}

/// Поворот стоящей прямо формы по курсу.
///
/// Поворот Bevy вокруг вертикали на угол θ переводит ось +X в точку
/// (cos θ, 0, -sin θ). Это курс (cos θ, sin θ) симуляции в осях Bevy,
/// поэтому угол курса годится как есть, без смены знака.
pub fn upright_rotation(yaw: f32) -> Quat {
    Quat::from_rotation_y(yaw)
}

/// Поворот корпуса техники, лежащего на рельефе в точке `ground_point`
/// (важны только её x и z) с курсом `yaw`.
pub fn hull_rotation(map: &Map, ground_point: Vec3, yaw: f32) -> Quat {
    // Направления «вперёд» и «вправо» для корпуса на ровной земле.
    // Правый борт формы это её ось +Z.
    let flat = upright_rotation(yaw);
    let forward = flat * Vec3::X;
    let right = flat * Vec3::Z;

    // Земля под серединами четырёх кромок корпуса.
    let half_length = VEHICLE_LENGTH / 2.0;
    let half_width = VEHICLE_WIDTH / 2.0;
    let nose = on_ground(map, ground_point + forward * half_length);
    let stern = on_ground(map, ground_point - forward * half_length);
    let starboard = on_ground(map, ground_point + right * half_width);
    let port = on_ground(map, ground_point - right * half_width);

    // Ось корпуса идёт от кормы к носу. Точки разнесены на длину
    // корпуса, поэтому вектор не нулевой и `normalize` безопасен.
    let along = (nose - stern).normalize();
    // Верх перпендикулярен и оси корпуса, и линии от борта к борту.
    // Порядок множителей такой, чтобы на ровной земле получилось «вверх»:
    // Z × X = Y.
    let up = (starboard - port).cross(along).normalize();
    // Поперечная ось считается заново из двух других: линия от борта
    // к борту на неровной земле не обязана быть перпендикулярна оси
    // корпуса, а осям поворота это нужно. X × Y = Z.
    let across = along.cross(up);

    // Матрица из трёх столбцов: куда смотрят оси X, Y и Z формы.
    Quat::from_mat3(&Mat3::from_cols(along, up, across))
}

/// Поза юнита на этой карте.
pub fn unit_pose(map: &Map, unit: &Unit) -> UnitPose {
    let yaw = heading_yaw(unit.heading);
    match unit.kind {
        UnitKind::Infantry => UnitPose {
            centre: standing_position(map, unit.position),
            rotation: upright_rotation(yaw),
        },
        UnitKind::Vehicle | UnitKind::Artillery => hull_pose(map, unit.position, unit.heading),
    }
}

/// Поза корпуса техники в точке `position` с курсом `heading`. Нужна
/// и юниту, и остову (`wreck_view.rs`).
pub fn hull_pose(map: &Map, position: Vec2Fixed, heading: Vec2Fixed) -> UnitPose {
    let ground_point = on_ground(map, world_position(position));
    let rotation = hull_rotation(map, ground_point, heading_yaw(heading));
    // Центр формы поднят над землёй вдоль верха корпуса, а не
    // по вертикали: тогда середина дна остаётся на земле
    // и корпус на склоне не уходит в неё краем.
    let hull_up = rotation * Vec3::Y;
    UnitPose {
        centre: ground_point + hull_up * (CUBE_SIZE / 2.0),
        rotation,
    }
}

/// На сколько форму техники нужно сдвинуть внутри её сущности, чтобы
/// дно корпуса было там же, где дно цилиндра пехоты: на `CUBE_SIZE / 2`
/// ниже центра. Тогда центр сущности у обоих видов на одной высоте
/// над землёй, и выделению не нужно знать вид юнита.
pub fn vehicle_mesh_offset() -> Vec3 {
    Vec3::new(0.0, (VEHICLE_HEIGHT - CUBE_SIZE) / 2.0, 0.0)
}

/// Где центр «носа» относительно центра сущности: на верхней грани
/// формы, вплотную к её переднему краю.
pub fn nose_offset(kind: UnitKind) -> Vec3 {
    // Передний край и верхняя грань формы этого вида.
    let (front, top) = match kind {
        UnitKind::Infantry => (INFANTRY_RADIUS, INFANTRY_HEIGHT / 2.0),
        UnitKind::Vehicle | UnitKind::Artillery => (
            VEHICLE_LENGTH / 2.0,
            vehicle_mesh_offset().y + VEHICLE_HEIGHT / 2.0,
        ),
    };
    Vec3::new(front - NOSE_LENGTH / 2.0, top + NOSE_HEIGHT / 2.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::fixed::Fixed as SimFixed;
    use sim::map::CellCoord;
    use sim::unit_store::UnitStore;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    /// Сравнение векторов с допуском: повороты считаются в `f32`
    /// с округлением.
    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-4
    }

    /// Склон, поднимающийся на восток: клетка в столбце x поднята
    /// на x метров. Углы клеток получают среднюю высоту соседей, поэтому
    /// правее x = 2 м земля это ровная наклонная плоскость: полметра
    /// вверх на каждый метр на восток. С севера на юг высота не меняется.
    fn ramp_map() -> Map {
        let mut map = Map::new(8, 8);
        for x in 0..8 {
            for y in 0..8 {
                let column = i32::try_from(x).expect("столбец помещается в i32");
                map.set_elevation(CellCoord { x, y }, SimFixed::from_int(column));
            }
        }
        map
    }

    /// Точка посреди склона `ramp_map`, в координатах Bevy.
    fn ramp_point() -> Vec3 {
        Vec3::new(8.0, 0.0, -8.0)
    }

    /// Юнит этого вида в точке симуляции (8, 8) с курсом на восток.
    fn unit_on_the_ramp(kind: UnitKind) -> Unit {
        let mut units = UnitStore::new();
        let id = units.spawn_kind(Vec2Fixed::from_ints(8, 8), kind);
        units.get(id).expect("юнит только что создан").clone()
    }

    #[test]
    fn yaw_is_the_angle_of_the_heading() {
        // С допуском: `atan2` вправе ошибиться в последнем знаке.
        let cases = [
            (Vec2Fixed::from_ints(1, 0), 0.0),
            (Vec2Fixed::from_ints(0, 1), FRAC_PI_2),
            (Vec2Fixed::from_ints(-1, 0), PI),
            (Vec2Fixed::from_ints(0, -1), -FRAC_PI_2),
        ];
        for (heading, expected) in cases {
            let yaw = heading_yaw(heading);
            assert!((yaw - expected).abs() < 1e-5, "курс {heading:?}: {yaw}");
        }
    }

    #[test]
    fn front_of_the_shape_points_where_the_unit_moves() {
        // Юнит, идущий по курсу, сдвигается в Bevy на
        // `world_position(курс) - world_position(ноль)`. Перёд формы
        // (ось +X после поворота) должен смотреть туда же.
        for heading in [
            Vec2Fixed::from_ints(1, 0),
            Vec2Fixed::from_ints(0, 1),
            Vec2Fixed::from_ints(-1, 0),
            Vec2Fixed::from_ints(0, -1),
        ] {
            let moves = world_position(heading) - world_position(Vec2Fixed::from_ints(0, 0));
            let front = upright_rotation(heading_yaw(heading)) * Vec3::X;
            assert!(close(front, moves), "курс {heading:?}: перёд {front}");
        }
    }

    #[test]
    fn hull_on_flat_ground_is_upright() {
        let map = Map::new(8, 8);
        for yaw in [0.0, FRAC_PI_4, FRAC_PI_2, PI, -2.0] {
            let hull = hull_rotation(&map, ramp_point(), yaw);
            let upright = upright_rotation(yaw);
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                assert!(close(hull * axis, upright * axis), "угол {yaw}, ось {axis}");
            }
        }
    }

    #[test]
    fn hull_facing_uphill_lifts_its_nose() {
        // Курс на восток, вверх по склону 1 к 2.
        let hull = hull_rotation(&ramp_map(), ramp_point(), 0.0);
        assert!(close(hull * Vec3::X, Vec3::new(1.0, 0.5, 0.0).normalize()));
        // Верх отклонён назад, к подножию.
        assert!(close(hull * Vec3::Y, Vec3::new(-0.5, 1.0, 0.0).normalize()));
        // Крена нет: поперечная ось горизонтальна.
        assert!(close(hull * Vec3::Z, Vec3::Z));
    }

    #[test]
    fn hull_across_the_slope_rolls() {
        // Курс на север, поперёк склона: правый борт смотрит на восток,
        // вверх по склону.
        let hull = hull_rotation(&ramp_map(), ramp_point(), FRAC_PI_2);
        // Ось корпуса горизонтальна и смотрит на север (-Z Bevy).
        assert!(close(hull * Vec3::X, Vec3::NEG_Z));
        // Правый борт выше левого.
        assert!(close(hull * Vec3::Z, Vec3::new(1.0, 0.5, 0.0).normalize()));
        assert!(close(hull * Vec3::Y, Vec3::new(-0.5, 1.0, 0.0).normalize()));
    }

    #[test]
    fn hull_axes_stay_perpendicular_on_uneven_ground() {
        // Холм-пирамида: под разными кромками корпуса разные треугольники.
        let mut map = Map::new(4, 4);
        map.set_elevation(CellCoord { x: 2, y: 2 }, SimFixed::from_int(4));

        for point in [
            Vec3::new(4.0, 0.0, -4.0),
            Vec3::new(5.0, 0.0, -5.0),
            Vec3::new(4.5, 0.0, -5.5),
            Vec3::new(6.0, 0.0, -3.0),
        ] {
            for yaw in [0.0, 0.7, FRAC_PI_2, 2.5, -1.3] {
                let hull = hull_rotation(&map, point, yaw);
                let along = hull * Vec3::X;
                let up = hull * Vec3::Y;
                let across = hull * Vec3::Z;
                for axis in [along, up, across] {
                    assert!((axis.length() - 1.0).abs() < 1e-4, "длина оси {axis}");
                }
                assert!(along.dot(up).abs() < 1e-4);
                assert!(along.dot(across).abs() < 1e-4);
                assert!(up.dot(across).abs() < 1e-4);
                // Корпус не переворачивается.
                assert!(up.y > 0.0);
            }
        }
    }

    #[test]
    fn infantry_stands_upright_on_a_slope() {
        let map = ramp_map();
        let unit = unit_on_the_ramp(UnitKind::Infantry);
        let pose = unit_pose(&map, &unit);
        assert_eq!(pose.rotation, upright_rotation(0.0));
        assert_eq!(pose.centre, standing_position(&map, unit.position));
    }

    #[test]
    fn vehicle_lies_on_the_slope_with_its_bottom_on_the_ground() {
        let map = ramp_map();
        let unit = unit_on_the_ramp(UnitKind::Vehicle);
        let pose = unit_pose(&map, &unit);

        let hull_up = pose.rotation * Vec3::Y;
        assert!(close(hull_up, Vec3::new(-0.5, 1.0, 0.0).normalize()));
        // Середина дна на половину `CUBE_SIZE` ниже центра вдоль верха
        // корпуса. Она лежит на земле под юнитом.
        let bottom = pose.centre - hull_up * (CUBE_SIZE / 2.0);
        let ground = on_ground(&map, world_position(unit.position));
        assert!(close(bottom, ground), "дно в {bottom}, земля в {ground}");
    }

    #[test]
    fn vehicle_on_flat_ground_has_the_same_centre_as_infantry() {
        let map = Map::new(8, 8);
        let infantry = unit_pose(&map, &unit_on_the_ramp(UnitKind::Infantry));
        let vehicle = unit_pose(&map, &unit_on_the_ramp(UnitKind::Vehicle));
        assert!(close(vehicle.centre, infantry.centre));
    }

    #[test]
    fn both_shapes_have_their_bottom_at_the_same_height() {
        let cylinder_bottom = -INFANTRY_HEIGHT / 2.0;
        let hull_bottom = vehicle_mesh_offset().y - VEHICLE_HEIGHT / 2.0;
        assert!((cylinder_bottom - hull_bottom).abs() < 1e-6);
    }

    #[test]
    fn nose_sits_on_top_at_the_front_edge() {
        // Пехота: верх цилиндра на высоте 1, передний край в 1 м от оси.
        assert_eq!(
            nose_offset(UnitKind::Infantry),
            Vec3::new(1.0 - NOSE_LENGTH / 2.0, 1.0 + NOSE_HEIGHT / 2.0, 0.0)
        );
        // Техника: верх корпуса на 1,2 м выше дна, то есть на 0,2 м выше
        // центра сущности; нос корпуса в 1,3 м от центра.
        let nose = nose_offset(UnitKind::Vehicle);
        assert!(close(
            nose,
            Vec3::new(1.3 - NOSE_LENGTH / 2.0, 0.2 + NOSE_HEIGHT / 2.0, 0.0)
        ));
    }
}
