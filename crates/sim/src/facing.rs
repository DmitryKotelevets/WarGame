//! Заданный курс: куда юнит смотрит, когда стоит.
//!
//! Курс задаёт команда `Command::Face`. «Ехать с курсом» это две команды
//! одного тика: сначала приказ ехать, за ним `Face`. Порядок важен: новый
//! приказ ехать или атаковать стирает прежний курс, и `Face`, поставленная
//! раньше него, пропала бы. Отдельно `Face` разворачивает стоящего.
//!
//! Курс не приказ: он не сдвигает юнит с места, не отменяет путь и цель.
//! В дороге он просто лежит в `Unit::facing` и ждёт. Сам поворот делает
//! `threat.rs`, потому что у курса стоящего юнита должен быть один хозяин,
//! а угроза важнее заданного курса.

use crate::movement::arrival_gap;
use crate::unit::{AttackReason, Unit, UnitId, UnitState};
use crate::unit_stats::UnitStats;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Применяет команду `Command::Face`: юниты `units` будут стоять лицом
/// вдоль `direction`. Погибшие пропускаются, повтор ничего не меняет.
pub fn order_face(world: &mut World, units: &[UnitId], direction: Vec2Fixed) {
    // У нулевого вектора направления нет, а у слишком короткого оно после
    // деления на длину выходит грубым (то же правило в `movement.rs`).
    if direction.length() <= arrival_gap() {
        return;
    }
    let direction = match direction.normalize() {
        Some(direction) => direction,
        None => panic!("order_face: a vector longer than the arrival gap has no direction"),
    };
    for &id in units {
        match world.units.get_mut(id) {
            Some(unit) => unit.facing = Some(direction),
            // Юнит погиб между командой и её тиком: обычный случай.
            None => continue,
        }
    }
}

/// Куда юниту сейчас доворачивать корпус по заданному курсу. `None`: курса
/// нет или не время.
pub fn wanted_facing(unit: &Unit, stats: &UnitStats) -> Option<Vec2Fixed> {
    if !unit.path.is_empty() || !unit.can_drive() {
        return None;
    }
    let may_turn = match unit.state {
        UnitState::Standing { .. } => true,
        // Сюда попадает только ждущий путь: он ещё в дороге.
        UnitState::Moving
        | UnitState::AttackMoving
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. } => false,
        UnitState::Attacking { reason, .. } => match reason {
            // Бьёт врага со своего места. Без башни корпусом целятся
            // (`attack.rs`), и курс ждёт конца боя.
            AttackReason::OnGuard { .. } => stats.turret.is_some(),
            // Ещё не приехал: остановился ради врага.
            AttackReason::OnTheMove { .. } => false,
            // Приказ атаковать важнее: цель может уйти, и за ней ехать.
            AttackReason::Ordered => false,
        },
    };
    if may_turn { unit.facing } else { None }
}
