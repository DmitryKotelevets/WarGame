//! Броня: какой стороной юнит встретил попадание и сколько урона прошло.
//!
//! Сторон три: лоб, борт и корма. Решает угол между курсом корпуса
//! и направлением полёта. Башня тут ни при чём: броня у корпуса. Угол
//! встречи с бронёй не считается, только сторона (`design.md`).
//!
//! Пробитие оружия сравнивается с бронёй стороны, случайности нет. Пробил:
//! урон полный. Не пробил: десятая часть, округлённая вниз. Совсем без
//! урона два одинаковых танка лоб в лоб не убили бы друг друга никогда.
//! А у винтовки десятая часть это ноль, и танку она не опасна.
//!
//! У пехоты броня нулевая: её пробивает любое оружие с любой стороны.

use crate::fixed::Fixed;
use crate::game_data::{GameData, WeaponStats};
use crate::unit::Unit;
use crate::vec2::Vec2Fixed;

/// Какой стороной корпуса юнит встретил попадание.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArmorSide {
    Front,
    /// Борт, левый или правый: броня у них одна.
    Side,
    Rear,
}

/// Толщина брони по сторонам, в тех же единицах, что пробитие оружия.
/// Крыша появится вместе с артиллерией (шаг 8.5.1): раньше по ней никто
/// не бьёт.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Armor {
    pub front: u32,
    pub side: u32,
    pub rear: u32,
}

impl Armor {
    /// Брони нет.
    pub const NONE: Armor = Armor {
        front: 0,
        side: 0,
        rear: 0,
    };

    /// Броня самой слабой стороны.
    pub fn weakest(&self) -> u32 {
        self.front.min(self.side).min(self.rear)
    }

    fn of_side(&self, side: ArmorSide) -> u32 {
        match side {
            ArmorSide::Front => self.front,
            ArmorSide::Side => self.side,
            ArmorSide::Rear => self.rear,
        }
    }
}

/// Чем кончилось попадание.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Strike {
    pub side: ArmorSide,
    pub is_pierced: bool,
    /// Урон после брони.
    pub damage: u32,
}

/// Какая часть урона проходит, если броня не пробита: одна десятая.
const UNPIERCED_DIVISOR: u32 = 10;

/// Косинус 45°. Чуть меньше настоящего (0,70711): ровно 45° это ещё лоб
/// или корма, и округление этого не меняет.
fn side_border_cos() -> Fixed {
    Fixed::from_ratio(707, 1000)
}

/// Сторона юнита с курсом `heading`, в которую попадает летящее вдоль
/// `flight`. Оба вектора длины 1.
pub fn side_hit(heading: Vec2Fixed, flight: Vec2Fixed) -> ArmorSide {
    // Летит навстречу курсу: косинус отрицательный.
    let along = heading.dot(flight);
    if along <= Fixed::ZERO - side_border_cos() {
        ArmorSide::Front
    } else if along >= side_border_cos() {
        ArmorSide::Rear
    } else {
        ArmorSide::Side
    }
}

/// Попадание в `target` чего-то летящего вдоль `flight` (вектор длины 1)
/// с уроном `damage` и пробитием `penetration`.
pub fn strike(
    game_data: &GameData,
    target: &Unit,
    flight: Vec2Fixed,
    damage: u32,
    penetration: u32,
) -> Strike {
    let side = side_hit(target.heading, flight);
    let armor = game_data.unit_stats(target.kind).armor.of_side(side);
    Strike {
        side,
        is_pierced: penetration >= armor,
        damage: damage_through(armor, damage, penetration),
    }
}

/// Сколько урона проходит сквозь броню толщины `armor`.
pub fn damage_through(armor: u32, damage: u32, penetration: u32) -> u32 {
    if penetration >= armor {
        damage
    } else {
        damage / UNPIERCED_DIVISOR
    }
}

/// Направление выстрела из `shooter` в `target`, вектор длины 1.
pub fn flight_to(shooter: &Unit, target: &Unit) -> Vec2Fixed {
    match (target.position - shooter.position).normalize() {
        Some(direction) => direction,
        // Юниты в одной точке: пуля летит туда, куда смотрит ствол.
        None => shooter.aim,
    }
}

/// Сколько урона один выстрел `shooter` нанёс бы `enemy` сейчас, в сторону,
/// которой тот повёрнут к стрелку. Ноль: стрелять незачем.
pub fn expected_damage(
    game_data: &GameData,
    weapon: &WeaponStats,
    shooter: &Unit,
    enemy: &Unit,
) -> u32 {
    let flight = flight_to(shooter, enemy);
    strike(game_data, enemy, flight, weapon.damage, weapon.penetration).damage
}
