//! Модули техники: гусеница, двигатель и орудие.
//!
//! Попадание, пробившее броню, может выбить модуль. Танк при этом жив, но
//! чего-то не может:
//! - без гусеницы не едет и не поворачивает корпус. Башня работает,
//!   а у кого её нет, тот бьёт только туда, куда уже смотрит;
//! - без двигателя едет втрое медленнее;
//! - без орудия не стреляет. Цель он выбирает и ствол ведёт как обычно:
//!   после ремонта выстрелит сразу, а «идя с атакой» не поедет безоружным
//!   сквозь врага.
//!
//! Что выбито, решает один бросок `World::rng`, шансы зависят от стороны.
//! Случайность нужна здесь затем, чтобы первое же попадание в борт
//! не останавливало танк наверняка: у него есть шанс уйти.
//!
//! Чинит экипаж, сам, за `UnitStats::module_repair_ticks`. Модули чинятся
//! одновременно, на ходу и в бою тоже. Строителя в игре пока нет, и без
//! этого танк стоял бы пробкой до конца боя.
//!
//! У пехоты модулей нет (`module_repair_ticks` это `None`), и случайных
//! чисел попадание в неё не тратит.

use crate::armor::ArmorSide;
use crate::event::{Hit, ModuleBroken, WorldEvent};
use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::world::World;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Module {
    Tracks,
    Engine,
    Gun,
}

/// Состояние модулей юнита: через сколько тиков каждый будет починен.
/// Ноль: цел.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modules {
    pub tracks: u32,
    pub engine: u32,
    pub gun: u32,
}

impl Modules {
    /// Всё цело.
    pub const INTACT: Modules = Modules {
        tracks: 0,
        engine: 0,
        gun: 0,
    };

    /// Выбивает модуль: ремонт займёт `ticks`. Уже выбитый чинится заново.
    pub fn break_module(&mut self, module: Module, ticks: u32) {
        match module {
            Module::Tracks => self.tracks = ticks,
            Module::Engine => self.engine = ticks,
            Module::Gun => self.gun = ticks,
        }
    }

    /// Ограничивает оставшийся ремонт сроком `ticks`: он мог стать короче
    /// от правки параметров.
    pub fn limit_repair(&mut self, ticks: u32) {
        self.tracks = self.tracks.min(ticks);
        self.engine = self.engine.min(ticks);
        self.gun = self.gun.min(ticks);
    }

    /// Выбитые модули и сколько тиков каждому осталось до конца ремонта.
    /// Для тех, кто показывает юнита: дампа и клиента.
    pub fn broken(&self) -> Vec<(Module, u32)> {
        let all = [
            (Module::Tracks, self.tracks),
            (Module::Engine, self.engine),
            (Module::Gun, self.gun),
        ];
        let mut broken = Vec::new();
        for (module, ticks) in all {
            if ticks > 0 {
                broken.push((module, ticks));
            }
        }
        broken
    }

    /// Записывает модули в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        let Modules {
            tracks,
            engine,
            gun,
        } = self;
        hasher.write_u32(*tracks);
        hasher.write_u32(*engine);
        hasher.write_u32(*gun);
    }
}

/// Во сколько раз медленнее едет юнит без двигателя.
fn engine_slowdown() -> Fixed {
    Fixed::from_int(3)
}

/// Наибольшая скорость юнита с такими модулями, если у целого она
/// `max_speed`.
pub fn speed_limit(modules: &Modules, max_speed: Fixed) -> Fixed {
    if modules.engine > 0 {
        max_speed / engine_slowdown()
    } else {
        max_speed
    }
}

/// Сколько граней у броска, который решает судьбу модулей.
const ROLL_SIDES: u32 = 6;

/// Что выбило попадание в сторону `side`, если выпало `roll` (от нуля
/// до `ROLL_SIDES`, не включая). Две грани из шести это главный модуль
/// стороны, одна второй, три ничего.
fn broken_by(side: ArmorSide, roll: u32) -> Option<Module> {
    let (main, other) = match side {
        ArmorSide::Front => (Module::Gun, Module::Tracks),
        ArmorSide::Side => (Module::Tracks, Module::Gun),
        ArmorSide::Rear => (Module::Engine, Module::Tracks),
        ArmorSide::Top => (Module::Engine, Module::Gun),
    };
    if roll < 2 {
        Some(main)
    } else if roll < 3 {
        Some(other)
    } else {
        None
    }
}

/// Решает, выбило ли попадание модуль. Зовёт `damage.rs` после урона:
/// у погибшего выбивать нечего.
pub fn damage_modules(world: &mut World, hit: &Hit) {
    if !hit.strike.is_pierced {
        return;
    }
    let unit = match world.units.get_mut(hit.target) {
        Some(unit) => unit,
        None => panic!("damage_modules: {:?} is not in the world", hit.target),
    };
    if unit.health == 0 {
        return;
    }
    let repair_ticks = match world.game_data.unit_stats(unit.kind).module_repair_ticks {
        Some(ticks) => ticks,
        None => return,
    };
    let roll = world.rng.next_below(ROLL_SIDES);
    if let Some(module) = broken_by(hit.strike.side, roll) {
        unit.modules.break_module(module, repair_ticks);
        world.events.push(WorldEvent::ModuleBroken(ModuleBroken {
            unit: hit.target,
            module,
        }));
    }
}

/// Система: чинит модули, каждый на один тик. В `World::step()` идёт
/// раньше атаки, движения и выстрелов: починенное в этом тике уже работает.
pub fn repair_modules(world: &mut World) {
    for unit in world.units.iter_mut() {
        let modules = &mut unit.modules;
        // Вычитание с остановкой на нуле: целый остаётся целым.
        modules.tracks = modules.tracks.saturating_sub(1);
        modules.engine = modules.engine.saturating_sub(1);
        modules.gun = modules.gun.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_side_has_its_own_chances() {
        let cases = [
            (ArmorSide::Front, Module::Gun, Module::Tracks),
            (ArmorSide::Side, Module::Tracks, Module::Gun),
            (ArmorSide::Rear, Module::Engine, Module::Tracks),
            (ArmorSide::Top, Module::Engine, Module::Gun),
        ];
        for (side, main, other) in cases {
            let mut results = Vec::new();
            for roll in 0..ROLL_SIDES {
                results.push(broken_by(side, roll));
            }
            let expected = vec![Some(main), Some(main), Some(other), None, None, None];
            assert_eq!(results, expected, "{side:?}");
        }
    }

    #[test]
    fn broken_lists_only_what_is_broken() {
        let mut modules = Modules::INTACT;
        assert!(modules.broken().is_empty());
        modules.break_module(Module::Gun, 5);
        modules.break_module(Module::Tracks, 9);
        assert_eq!(
            modules.broken(),
            vec![(Module::Tracks, 9), (Module::Gun, 5)]
        );
    }
}
