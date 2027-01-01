//! Урон и гибель: попадание отнимает здоровье, ноль здоровья это смерть.
//!
//! Сюда ведут оба пути: снаряд (`shell.rs`) и винтовка (`firing.rs`).
//! Обе системы сначала собирают все попадания, а потом отдают их сюда
//! списком: пока решается, кто в кого попал, здоровье ни у кого не меняется.
//! Поэтому двое, выстрелившие друг в друга в одном тике, получают урон оба,
//! и меньший номер юнита преимущества не даёт.
//!
//! Погибший не исчезает сразу: здесь он только отмечается, а из мира его
//! убирает конец `step()`. До тех пор он стоит на месте и может принять
//! на себя ещё одно попадание. Чистить чужие списки не нужно: цель, запрос
//! пути и стрелявший записаны номером с поколением, и погибшего по нему
//! просто не найдут.

use crate::event::{Died, Hit, WorldEvent};
use crate::modules::damage_modules;
use crate::unit::UnitId;
use crate::world::World;

/// Отнимает здоровье за каждое попадание, выбивает модули и записывает
/// события.
pub fn apply_hits(world: &mut World, hits: &[Hit]) {
    for hit in hits {
        // Сначала попадание, потом урон: гибель идёт в списке следом
        // за тем попаданием, которое убило.
        world.events.push(WorldEvent::Hit(*hit));
        apply_damage(world, hit.target, hit.strike.damage);
        damage_modules(world, hit);
    }
}

/// Отнимает у юнита `damage` здоровья. Если здоровья не осталось, юнит
/// погибает: отмечается на удаление и попадает в события.
///
/// Других мест, где здоровье убывает, в симуляции нет.
pub fn apply_damage(world: &mut World, target: UnitId, damage: u32) {
    let unit = match world.units.get_mut(target) {
        Some(unit) => unit,
        // Попадания решаются по нынешним юнитам, а удаляются они только
        // в конце тика.
        None => panic!("apply_damage: {target:?} is not in the world"),
    };
    // Убит раньше в этом же тике: второй раз не погибнет.
    if unit.health == 0 {
        return;
    }
    // Сравнение до вычитания: `u32` не бывает меньше нуля.
    if unit.health > damage {
        unit.health -= damage;
        return;
    }
    unit.health = 0;
    let died = Died {
        unit: unit.id,
        kind: unit.kind,
        position: unit.position,
    };
    world.units.mark_for_removal(target);
    world.events.push(WorldEvent::Died(died));
}
