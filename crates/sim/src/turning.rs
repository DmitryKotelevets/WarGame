//! Поворот курса юнита к желаемому направлению.
//!
//! Курс (`Unit::heading`) это вектор длины 1. Угла в градусах нигде нет:
//! чтобы повернуть вектор на шаг, достаточно косинуса и синуса этого
//! шага, а они записаны числами в `unit_stats.rs`. Так симуляции
//! не нужна тригонометрия на `Fixed`.
//!
//! Два вопроса, на которые отвечает модуль:
//! - каким станет курс через тик (`turn_towards`);
//! - смотрит ли юнит достаточно близко к нужному направлению, чтобы
//!   ехать, а не разворачиваться на месте (`is_on_course`).
//!
//! Сравнение углов везде идёт через скалярное произведение: у векторов
//! длины 1 это косинус угла между ними, и чем он больше, тем угол меньше.

use crate::fixed::Fixed;
use crate::unit_stats::Turning;
use crate::vec2::Vec2Fixed;

/// Косинус половины «конуса езды»: юнит едет, пока угол между курсом
/// и желаемым направлением меньше 45° (cos 45° = 0,707107). При большем
/// угле он стоит и разворачивается.
///
/// Это функция, а не константа: `Fixed::from_ratio` нельзя вызвать при
/// объявлении `const`.
pub fn drive_cone_cos() -> Fixed {
    Fixed::from_ratio(707_107, 1_000_000)
}

/// Курс через один тик: `heading`, довёрнутый к `desired`.
///
/// Оба вектора длины 1. Если до цели не больше шага поворота, ответ
/// равен `desired` бит в бит: курс не дрожит вокруг цели. Если `desired`
/// смотрит ровно назад, поворот идёт влево.
pub fn turn_towards(heading: Vec2Fixed, desired: Vec2Fixed, turning: Turning) -> Vec2Fixed {
    let (reach_cos, step_cos, step_sin) = match turning {
        Turning::Instant => return desired,
        Turning::PerTick {
            reach_cos,
            step_cos,
            step_sin,
        } => (reach_cos, step_cos, step_sin),
    };

    // До цели не больше шага: встаём ровно на неё.
    if heading.dot(desired) >= reach_cos {
        return desired;
    }

    // В какую сторону ближе. `perp_dot` больше нуля, если цель слева
    // от курса (поворот от оси X к оси Y). Ноль здесь бывает, только
    // когда цель ровно сзади: тогда тоже влево.
    let sin = if heading.perp_dot(desired) >= Fixed::ZERO {
        step_sin
    } else {
        -step_sin
    };

    // Поворот вектора на угол: новый x это `x·cos − y·sin`, новый y
    // это `x·sin + y·cos`. Отрицательный синус поворачивает вправо.
    let turned = Vec2Fixed::new(
        heading.x * step_cos - heading.y * sin,
        heading.x * sin + heading.y * step_cos,
    );

    // Умножения округляют, и за сотни поворотов длина вектора уплыла бы
    // от 1. Нормализация каждый раз возвращает её на место.
    match turned.normalize() {
        Some(turned) => turned,
        None => panic!("turn_towards: heading {heading:?} has zero length"),
    }
}

/// Смотрит ли юнит с курсом `heading` достаточно близко к направлению
/// `desired`, чтобы ехать.
pub fn is_on_course(heading: Vec2Fixed, desired: Vec2Fixed) -> bool {
    heading.dot(desired) >= drive_cone_cos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::UnitKind;
    use crate::unit_stats::reference_stats;

    fn east() -> Vec2Fixed {
        Vec2Fixed::from_ints(1, 0)
    }

    fn north() -> Vec2Fixed {
        Vec2Fixed::from_ints(0, 1)
    }

    /// Направление длины 1 в сторону точки (x, y).
    fn towards(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
            .normalize()
            .expect("вектор не нулевой")
    }

    fn vehicle_turning() -> Turning {
        reference_stats(UnitKind::Vehicle).turning
    }

    /// Сколько шагов поворота нужно, чтобы курс стал равен цели.
    fn steps_to_reach(start: Vec2Fixed, desired: Vec2Fixed) -> u32 {
        let mut heading = start;
        let mut steps = 0;
        while heading != desired {
            heading = turn_towards(heading, desired, vehicle_turning());
            steps += 1;
            assert!(steps <= 200, "курс не дошёл до цели за 200 шагов");
            // Длина курса не уплывает.
            let error = (heading.length() - Fixed::ONE).abs();
            assert!(
                error < Fixed::from_ratio(1, 10_000),
                "длина {:?}",
                heading.length()
            );
        }
        steps
    }

    #[test]
    fn instant_turn_gives_the_desired_direction() {
        let desired = towards(-3, 7);
        assert_eq!(turn_towards(east(), desired, Turning::Instant), desired);
        // Ровно назад тоже за один раз.
        assert_eq!(turn_towards(east(), -east(), Turning::Instant), -east());
    }

    #[test]
    fn angle_smaller_than_the_step_gives_the_desired_direction() {
        // Около 1°: тангенс 1/60.
        let desired = towards(60, 1);
        assert_eq!(turn_towards(east(), desired, vehicle_turning()), desired);
        assert_eq!(turn_towards(east(), east(), vehicle_turning()), east());
    }

    #[test]
    fn large_angle_is_turned_by_one_step_towards_the_target() {
        // Допуск: дроби косинуса и синуса записаны с шестью знаками,
        // и повёрнутый вектор ещё нормализуется.
        let tolerance = Fixed::from_ratio(1, 100_000);
        let cos = Fixed::from_ratio(998_630, 1_000_000);
        let sin = Fixed::from_ratio(52_336, 1_000_000);

        // Цель слева (север): курс повернулся на 3° влево.
        let left = turn_towards(east(), north(), vehicle_turning());
        assert!((left.x - cos).abs() < tolerance);
        assert!((left.y - sin).abs() < tolerance);

        // Цель справа (юг): то же зеркально, бит в бит.
        let right = turn_towards(east(), -north(), vehicle_turning());
        assert_eq!(right.x, left.x);
        assert_eq!(right.y, -left.y);
    }

    #[test]
    fn quarter_turn_takes_thirty_steps_either_way() {
        assert_eq!(steps_to_reach(east(), north()), 30);
        assert_eq!(steps_to_reach(east(), -north()), 30);
        assert_eq!(steps_to_reach(north(), -east()), 30);
    }

    #[test]
    fn turn_straight_back_goes_left_and_takes_sixty_steps() {
        let first = turn_towards(east(), -east(), vehicle_turning());
        // Влево от востока это север: y растёт.
        assert!(first.y > Fixed::ZERO);
        assert_eq!(steps_to_reach(east(), -east()), 60);
    }

    #[test]
    fn unit_is_on_course_within_forty_five_degrees() {
        assert!(is_on_course(east(), east()));
        // Около 43°: тангенс 14/15.
        assert!(is_on_course(east(), towards(15, 14)));
        assert!(is_on_course(east(), towards(15, -14)));
        // Около 47°.
        assert!(!is_on_course(east(), towards(14, 15)));
        assert!(!is_on_course(east(), north()));
        assert!(!is_on_course(east(), -east()));
    }
}
