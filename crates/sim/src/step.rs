//! Один тик симуляции.
//!
//! `World::step()` это единственное место, где мир меняется во времени,
//! и единственное место, где записан порядок работы внутри тика.
//! Порядок это часть правил игры: если поменять местами две системы,
//! тот же реплей даст другой результат. Поэтому системы вызываются
//! обычными строками подряд, сверху вниз, без списков и регистрации:
//! порядок виден глазами и проходится отладчиком.
//!
//! Новая система добавляется сюда одной строкой, а её код живёт в своём
//! модуле.

use crate::attack::update_attacks;
use crate::blocked_stop::stop_blocked_units;
use crate::collision::resolve_collisions;
use crate::command::apply_commands;
use crate::firing::fire_weapons;
use crate::invariants::check_invariants;
use crate::lost_point::request_lost_paths;
use crate::modules::repair_modules;
use crate::movement::move_units;
use crate::path_queue::process_path_requests;
use crate::place_swap::swap_places;
use crate::post_return::return_to_posts;
use crate::shell::move_shells;
use crate::spatial_grid::SpatialGrid;
use crate::take_cover::take_cover;
use crate::threat::face_threats;
use crate::turret::turn_turrets;
use crate::world::World;
use crate::wreck::{leave_wrecks, remove_old_wrecks};

impl World {
    /// Продвигает мир ровно на один тик.
    ///
    /// Порядок: очистка событий, команды, ремонт модулей, сетка соседей, атака, потерянные точки пути,
    /// запросы пути, обмен местами в группе, возврат сбитых на места,
    /// движение с избеганием, сетка соседей заново, выбор укрытия, разворот стоящих к угрозе или заданному курсу,
    /// башни, выстрелы, полёт снарядов, столкновения,
    /// остановка упёршихся, остовы (старые, потом новые), удаление, счётчик тика.
    pub fn step(&mut self) {
        // События прошлого тика больше не нужны: в списке всегда лежит
        // только то, что случилось за последний шаг.
        self.events.clear();

        // Команды идут первыми: приказ, отданный на этот тик, действует
        // уже в этом тике.
        apply_commands(self);

        // Ремонт идёт раньше атаки, движения и выстрелов: починенное
        // в этом тике уже работает. После команд: смена параметров могла
        // укоротить срок.
        repair_modules(self);

        // Сетка соседей до движения: атаке и избеганию нужны позиции,
        // с которых юниты в этом тике стартуют. До самого движения
        // позиций никто не меняет, а новые юниты уже созданы командами.
        // Сетка это снимок, а не состояние мира: он живёт в локальной
        // переменной, в `World` и в хеш не входит.
        let grid_before_movement = SpatialGrid::build(&self.map, &self.units);

        // Атака идёт до запросов пути: запрос к цели обслуживается в этом
        // же тике.
        update_attacks(self, &grid_before_movement);

        // После команд: новый приказ уже отменил старый путь, и обход
        // к его точке не нужен. Перед запросами пути: обход готов в этом
        // же тике, если очередь свободна.
        request_lost_paths(self);

        // Запросы пути идут после команд и перед движением: приказ этого
        // тика уже стоит в очереди, а путь, найденный в этом тике,
        // движение сразу и использует.
        process_path_requests(self);

        // Обмен местами идёт перед движением: юнит, получивший чужой путь,
        // едет по нему уже в этом тике. Позиций он не меняет, поэтому
        // сетка выше годится и ему, и движению.
        swap_places(self, &grid_before_movement);

        // Возврат идёт после обмена: юнит, которого обмен отправил
        // на новое место, на старое уже не вернётся. И перед движением,
        // чтобы тронуться в этом же тике.
        return_to_posts(self, &grid_before_movement);

        // Движение идёт после команд и путей: если бюджета поиска
        // хватило, юнит делает первый шаг в том же тике, в котором
        // получил приказ. Внутри движения юнит отворачивает от соседей
        // на пути (`avoidance.rs`).
        let arrived = move_units(self, &grid_before_movement);

        // Вторая сетка, после движения: первая устарела, а столкновениям
        // нужны позиции, в которые юниты только что приехали.
        let grid_after_movement = SpatialGrid::build(&self.map, &self.units);

        // Укрытие ищут те, кто доехал в этом тике, поэтому сразу после
        // движения: врага на дальности отряд заметит только в следующем
        // тике, когда уже идёт к укрытию. Позиций система не меняет, сетка
        // остаётся верной.
        take_cover(self, &grid_after_movement, &arrived);

        // Стоящие поворачиваются лбом к угрозе или к заданному курсу после
        // движения: видно, кто приехал и откуда теперь грозят. И перед башнями: башня без
        // цели возвращается к курсу корпуса, и он должен быть окончательным.
        face_threats(self, &grid_after_movement);

        // Башни поворачиваются после движения: курс корпуса и место цели
        // в этом тике уже окончательные. И перед выстрелом, чтобы
        // довернувшийся ствол выстрелил сразу.
        turn_turrets(self);

        // Стрельба идёт здесь, потому что вторая сетка точно совпадает
        // с позициями юнитов только до столкновений. Сначала выстрелы,
        // потом полёт: снаряд вылетает в тот же тик, в котором выпущен.
        // Урон отнимают обе системы (`damage.rs`), каждая в своём конце.
        fire_weapons(self, &grid_after_movement);
        move_shells(self, &grid_after_movement);

        // Столкновения идут после движения и до удаления: расталкиваются
        // итоговые позиции тика, а отмеченный на удаление юнит в этом
        // тике ещё занимает место.
        resolve_collisions(self, &grid_after_movement);

        // Упёршиеся останавливаются после столкновений: только теперь
        // видно, продвинулся ли юнит.
        stop_blocked_units(self, &grid_after_movement);

        // Старые остовы уходят раньше, чем ставятся новые: машина, погибшая
        // в клетке старого остова, оставит в ней свой.
        remove_old_wrecks(self);

        // Остовы ставятся, пока погибшие ещё в мире: место и курс берутся
        // у них. И после всех систем: карта посреди тика не меняется,
        // новую все увидят со следующего.
        leave_wrecks(self);

        // Удаление идёт после всех систем: каждая из них видела один
        // и тот же набор юнитов, а снаружи (клиент, хеш) после шага
        // отмеченных уже нет.
        self.units.remove_marked();

        // Счётчик растёт последним: всё, что выше, работало с номером
        // тика, который сейчас считается. После шага `tick` равен числу
        // выполненных шагов.
        self.tick = self.tick.next();

        // Самопроверка идёт после всего, включая счётчик: правила
        // сформулированы для мира после шага. Только в отладочной сборке:
        // в выпускной условие ложно и компилятор выбрасывает вызов.
        // Это не система: мир она не меняет.
        if cfg!(debug_assertions) {
            check_invariants(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::map::Map;
    use crate::tick::Tick;
    use crate::unit::UnitId;
    use crate::vec2::Vec2Fixed;
    use crate::world::World;

    #[test]
    fn step_advances_tick_by_one() {
        let mut world = World::new(0, Map::new(8, 8));
        world.step();
        assert_eq!(world.tick, Tick::from_raw(1));
    }

    #[test]
    fn hundred_steps_give_tick_hundred() {
        let mut world = World::new(0, Map::new(8, 8));
        for _ in 0..100 {
            world.step();
        }
        assert_eq!(world.tick, Tick::from_raw(100));
    }

    #[test]
    fn step_in_empty_world_keeps_it_empty() {
        let mut world = World::new(0, Map::new(8, 8));
        world.step();
        assert!(world.units.is_empty());
    }

    #[test]
    fn step_does_not_touch_the_rng() {
        // В пустом мире никто не стреляет, а случайные числа берут только
        // выстрелы винтовок (`combat_tests.rs`).
        let mut world = World::new(123, Map::new(8, 8));
        let state_before = world.rng.state();
        world.step();
        assert_eq!(world.rng.state(), state_before);
    }

    #[test]
    fn step_removes_marked_and_keeps_the_rest() {
        let mut world = World::new(0, Map::new(8, 8));
        let stays = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        let dies = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        world.units.mark_for_removal(dies);

        world.step();

        assert_eq!(world.units.get(dies), None);
        assert_eq!(world.units.len(), 1);
        let unit = world.units.get(stays).expect("юнит никто не отмечал");
        assert_eq!(unit.id, stays);
        assert_eq!(unit.position, Vec2Fixed::from_ints(1, 2));
    }

    #[test]
    fn marked_unit_is_removed_by_the_same_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let dies = world.units.spawn(Vec2Fixed::ZERO);
        world.units.mark_for_removal(dies);

        world.step();

        // Ячейка уже свободна: новый юнит занимает её со следующим
        // поколением. Если бы удаление отложилось на следующий шаг,
        // новый юнит получил бы ячейку 1.
        let new = world.units.spawn(Vec2Fixed::ZERO);
        assert_eq!(
            new,
            UnitId {
                index: 0,
                generation: 1
            }
        );
    }
}
