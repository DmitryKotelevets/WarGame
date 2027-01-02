//! Режим юнита: как он ведёт себя, когда приказа нет.
//!
//! Режим задаёт игрок командой `Command::SetStance`, и он сохраняется, пока
//! не задан другой: новый приказ его не отменяет. Приказ важнее режима:
//! юнит, который держит позицию, по приказу едет, а тот, кто не открывает
//! огонь, по приказу `Command::Attack` стреляет.
//!
//! Здесь только сам режим и его смена. Как он действует:
//! - `HoldPosition`: `enemy_hold.rs` (свои не сдвигают) и `blocked_stop.rs`
//!   (упёршийся в такой строй останавливается);
//! - `HoldFire`: `attack.rs` (сам цель не берёт);
//! - `Defensive` и `Aggressive`: `pursuit.rs` (сам подъезжает к врагу,
//!   но не дальше предела от своего поста). Больше ничем они не отличаются.

use crate::hash::StateHasher;
use crate::unit::{AttackReason, UnitId, UnitState};
use crate::world::World;

/// Режим юнита.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stance {
    /// Обычный, с ним юнит создаётся: стоящий стреляет по врагам
    /// на дальности и подъезжает к ним недалеко
    /// (`GameData::defensive_chase`), а своим, кто едет мимо, уступает
    /// дорогу.
    Defensive,
    /// Держать позицию: как обычный, но стоящего свои не сдвигают.
    HoldPosition,
    /// Не открывать огонь: сам ни на кого не нападает и на огонь
    /// не отвечает.
    HoldFire,
    /// Агрессивный: как обычный, но подъезжает к врагу издалека
    /// (`GameData::aggressive_chase`).
    Aggressive,
}

impl Stance {
    /// Записывает режим в хеш. Номер режима часть формата хеша.
    pub fn hash_into(self, hasher: &mut StateHasher) {
        match self {
            Stance::Defensive => hasher.write_u8(0),
            Stance::HoldPosition => hasher.write_u8(1),
            Stance::HoldFire => hasher.write_u8(2),
            Stance::Aggressive => hasher.write_u8(3),
        }
    }
}

/// Применяет команду `Command::SetStance`. Погибшие в списке пропускаются,
/// повтор ничего не меняет.
///
/// «Держать позицию» значит держать то место, где юнита застала команда.
/// Поэтому сбитый с поста на него уже не возвращается. Кто выполняет
/// приказ, тот едет дальше и будет держать место, куда приедет.
pub fn set_stance(world: &mut World, units: &[UnitId], stance: Stance) {
    for &id in units {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            // Юнит погиб между командой и её тиком: обычный случай.
            None => continue,
        };
        unit.stance = stance;
        match stance {
            Stance::HoldPosition => {}
            Stance::Defensive | Stance::HoldFire | Stance::Aggressive => continue,
        }
        match unit.state {
            UnitState::Standing { .. }
            | UnitState::Returning { .. }
            | UnitState::TakingCover { .. } => {
                unit.stand_here();
                // Возвращавшийся мог ждать обход к прежнему посту.
                world.path_queue.forget_unit(id);
            }
            UnitState::Attacking { target, reason } => match reason {
                AttackReason::OnGuard { .. } => {
                    // Он мог ехать к врагу: теперь встаёт.
                    unit.path.clear();
                    let post = unit.position;
                    let reason = AttackReason::OnGuard { post };
                    unit.state = UnitState::Attacking { target, reason };
                }
                AttackReason::Ordered | AttackReason::OnTheMove { .. } => {}
            },
            UnitState::Moving | UnitState::AttackMoving => {}
        }
    }
}
