//! Урон: попадание отнимает здоровье и становится событием.
//!
//! Сюда ведут оба пути: снаряд (`shell.rs`) и винтовка (`firing.rs`).
//! Обе системы сначала собирают все попадания, а потом отдают их сюда
//! списком: пока решается, кто в кого попал, здоровье ни у кого не меняется.
//! Поэтому двое, выстрелившие друг в друга в одном тике, получают урон оба,
//! и меньший номер юнита преимущества не даёт.

use crate::event::{Hit, WorldEvent};
use crate::unit::UnitId;
use crate::world::World;

/// Отнимает здоровье за каждое попадание и записывает события.
pub fn apply_hits(world: &mut World, hits: &[Hit]) {
    for hit in hits {
        apply_damage(world, hit.target, hit.damage);
        world.events.push(WorldEvent::Hit(*hit));
    }
}

/// Отнимает у юнита `damage` здоровья, но оставляет не меньше единицы.
///
/// Единица это заглушка до шага 7.7, где юнит с нулём здоровья погибнет.
/// Пока гибели нет, ноль нарушил бы правило «здоровье от 1»
/// (`invariants.rs`). Других мест, где здоровье убывает, в симуляции нет.
pub fn apply_damage(world: &mut World, target: UnitId, damage: u32) {
    let unit = match world.units.get_mut(target) {
        Some(unit) => unit,
        // Попадания решаются по нынешним юнитам, а удаляются они только
        // в конце тика.
        None => panic!("apply_damage: {target:?} is not in the world"),
    };
    // Сравнение до вычитания: `u32` не бывает меньше нуля.
    unit.health = if unit.health > damage {
        unit.health - damage
    } else {
        1
    };
}
