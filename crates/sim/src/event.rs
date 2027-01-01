//! События: что случилось в мире за последний тик.
//!
//! Состояние мира говорит, как всё стоит сейчас, но не говорит, что
//! произошло. Выстрел винтовки не оставляет в мире ничего, кроме
//! убавившегося здоровья, а клиенту нужно показать огонь и попадание.
//! Поэтому системы записывают события в `World::events`.
//!
//! Список живёт один тик: `step()` очищает его первым делом. Кто хочет
//! увидеть все события, читает список после каждого шага.
//!
//! События это выход симуляции, а не её состояние. Системы их не читают,
//! и в хеш мира они не входят.

use crate::armor::Strike;
use crate::fixed::Fixed;
use crate::modules::Module;
use crate::unit::{UnitId, UnitKind};
use crate::vec2::Vec2Fixed;

/// Одно событие.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorldEvent {
    Shot(Shot),
    Exploded(Exploded),
    Hit(Hit),
    ModuleBroken(ModuleBroken),
    Died(Died),
}

/// Выстрел из любого оружия. Попал ли он, говорит отдельное событие `Hit`:
/// у винтовки в том же тике, у снаряда позже. Промах это `Shot` без `Hit`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shot {
    pub shooter: UnitId,
    /// Вид стрелка: по нему видно, из чего стреляли. Записан здесь, как
    /// и место цели, потому что оба могли погибнуть в этом же тике,
    /// и после шага в мире их уже не найти.
    pub shooter_kind: UnitKind,
    /// В кого целились. Снаряд может попасть в другого.
    pub target: UnitId,
    /// Откуда стреляли.
    pub from: Vec2Fixed,
    /// Где в момент выстрела стояла цель.
    pub to: Vec2Fixed,
}

/// Взрыв навесного снаряда. Кого он задел, говорят события `Hit` после него.
/// Без них взрыв это промах.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Exploded {
    /// Кто стрелял. Пока летел снаряд, он мог исчезнуть из мира.
    pub shooter: UnitId,
    pub position: Vec2Fixed,
    pub radius: Fixed,
}

/// Попадание.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    /// Кто стрелял. Пока летел снаряд, он мог исчезнуть из мира.
    pub shooter: UnitId,
    /// В кого попали.
    pub target: UnitId,
    /// Где: у снаряда точка касания, у винтовки и взрыва место цели.
    pub position: Vec2Fixed,
    /// Куда летело, вектор длины 1: по нему решалась сторона брони, а по
    /// `position` её не узнать, снаряд мог задеть край круга. `None`:
    /// навесной снаряд, он падает сверху.
    pub flight: Option<Vec2Fixed>,
    /// В какую сторону, пробита ли броня и сколько урона прошло. Здоровья
    /// могло убавиться меньше: см. `damage.rs`.
    pub strike: Strike,
}

/// У юнита выбит модуль. Идёт сразу за попаданием, которое это сделало.
/// О починке события нет: она видна по самому юниту.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModuleBroken {
    pub unit: UnitId,
    pub module: Module,
}

/// Гибель. Идёт сразу за попаданием, которое убило, и на каждого погибшего
/// ровно одна. После шага юнита в мире уже нет, поэтому всё, что о нём
/// нужно знать, записано здесь.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Died {
    pub unit: UnitId,
    pub kind: UnitKind,
    pub position: Vec2Fixed,
}
