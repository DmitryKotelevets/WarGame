//! Параметры игры: юниты, оружие, остовы и пределы погони.
//!
//! `GameData` лежит в мире (`World::game_data`) и входит в хеш: два мира
//! с разной скоростью танка это разные миры, даже если юниты стоят
//! в одних и тех же точках.
//!
//! Числа приходят из файла `data/game.txt`. Файлов симуляция не читает:
//! клиент читает текст, крейт `data` превращает его в `GameData`. Если
//! файл поправили во время игры, новые числа приходят командой
//! `SetGameData`, как любое изменение мира снаружи.
//!
//! Параметры хранятся по полю на вид, а не списком: видов два, они
//! названы в `UnitKind`, и забыть один из них нельзя.

use crate::armor::Armor;
use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::squad::{MAX_SQUAD, reload_ticks_of_unit};
use crate::unit::UnitKind;
use crate::unit_stats::{Turning, UnitStats, reference_stats};
use crate::world::World;

/// Номер оружия в списке `GameData::weapons`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WeaponId(pub u32);

/// Параметры оружия.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WeaponStats {
    /// Дальность, единиц мира.
    pub range: Fixed,
    /// Сколько тиков между выстрелами. У отряда это время целого, с потерями
    /// оно растёт (`squad.rs`).
    pub reload_ticks: u32,
    /// Урон одного попадания, если броня пробита. Взрыв наносит его каждому
    /// бойцу отряда.
    pub damage: u32,
    /// Какую броню оружие пробивает (`armor.rs`).
    pub penetration: u32,
    /// Скорость снаряда, единиц мира за тик. `None`: снаряда нет, оружие
    /// действует мгновенно (стрелковое, `firing.rs`).
    pub shell_speed: Option<Fixed>,
    /// Стрельба навесом. `None`: оружие бьёт прямо.
    pub lob: Option<LobStats>,
}

/// Чем навесное оружие отличается от прямого (`lobbed.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LobStats {
    /// Радиус взрыва, единиц мира.
    pub blast_radius: Fixed,
    /// Насколько далеко от точки прицеливания может лечь снаряд
    /// при стрельбе на полную дальность, единиц мира.
    pub scatter: Fixed,
    /// Наименьшая дальность, единиц мира: кто ближе, в того не выстрелить.
    /// Ноль: бьёт и в упор.
    pub min_range: Fixed,
}

impl WeaponStats {
    /// Наименьшая дальность. У прямого оружия её нет, то есть ноль.
    pub fn min_range(&self) -> Fixed {
        match self.lob {
            Some(lob) => lob.min_range,
            None => Fixed::ZERO,
        }
    }
}

/// Все параметры игры.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GameData {
    pub infantry: UnitStats,
    pub vehicle: UnitStats,
    pub artillery: UnitStats,
    /// Оружие. Юнит называет своё номером в этом списке.
    pub weapons: Vec<WeaponStats>,
    /// Сколько тиков лежит остов техники (`wreck.rs`).
    pub wreck_ticks: u32,
    /// Как далеко от поста стоящий без приказа отъезжает к врагу
    /// в режиме `Stance::Defensive`, единиц мира. Ноль: не едет вовсе.
    pub defensive_chase: Fixed,
    /// То же в режиме `Stance::Aggressive`.
    pub aggressive_chase: Fixed,
}

impl GameData {
    /// Образцовые параметры: на них стоят тесты и эталонные хеши.
    /// С файлом игры они не связаны и вместе с балансом не меняются.
    pub fn reference() -> GameData {
        GameData {
            infantry: reference_stats(UnitKind::Infantry),
            vehicle: reference_stats(UnitKind::Vehicle),
            artillery: reference_stats(UnitKind::Artillery),
            weapons: vec![
                // Винтовка: номер 0, у пехоты.
                WeaponStats {
                    range: Fixed::from_int(30),
                    reload_ticks: 30,
                    damage: 5,
                    // Ноль: брони в образцовых параметрах нет.
                    penetration: 0,
                    shell_speed: None,
                    lob: None,
                },
                // Пушка: номер 1, у техники.
                WeaponStats {
                    range: Fixed::from_int(40),
                    reload_ticks: 120,
                    damage: 60,
                    penetration: 0,
                    // 120 м/с.
                    shell_speed: Some(Fixed::from_int(4)),
                    lob: None,
                },
                // Гаубица: номер 2, у артиллерии.
                WeaponStats {
                    range: Fixed::from_int(80),
                    reload_ticks: 240,
                    damage: 60,
                    penetration: 0,
                    // 40 м/с.
                    shell_speed: Some(Fixed::from_ratio(4, 3)),
                    lob: Some(LobStats {
                        blast_radius: Fixed::from_int(5),
                        scatter: Fixed::from_int(6),
                        min_range: Fixed::from_int(25),
                    }),
                },
            ],
            // Минута.
            wreck_ticks: 1800,
            defensive_chase: Fixed::from_int(10),
            aggressive_chase: Fixed::from_int(30),
        }
    }

    /// Образцовые параметры с бронёй и модулями: для сценариев со строкой `armor`
    /// и тестов брони. Отдельный набор, а не правка `reference`: прежние
    /// тесты и сценарии проверяют другие правила, и броня сделала бы
    /// пехоту в них бессильной.
    pub fn reference_with_armor() -> GameData {
        let mut data = GameData::reference();
        data.vehicle.armor = Armor {
            front: 150,
            side: 80,
            rear: 40,
            top: 30,
        };
        // 25 секунд.
        data.vehicle.module_repair_ticks = Some(750);
        // Тонкая броня: её пробивает и винтовка.
        data.artillery.armor = Armor {
            front: 10,
            side: 10,
            rear: 10,
            top: 10,
        };
        data.artillery.module_repair_ticks = Some(750);
        // Винтовка танку не опасна ни с какой стороны, пушка пробивает
        // борт и корму, но не лоб.
        data.weapons[0].penetration = 10;
        data.weapons[1].penetration = 100;
        // Крышу танка гаубица пробивает.
        data.weapons[2].penetration = 50;
        data
    }

    /// Включает настоящие отряды: для сценариев со строкой `squads` и тестов
    /// отряда. Те же четыре числа, что в `data/game.txt` у отряда и гаубицы.
    /// Меняет готовый набор, а не строит свой: отряды нужны и с бронёй,
    /// и без неё.
    pub fn use_squads(&mut self) {
        self.infantry.squad = Some(5);
        // По 40 на бойца: столько же, сколько у отряда из одного.
        self.infantry.max_health = 200;
        // Впятером вместо секунды: каждый по-прежнему стреляет раз в секунду.
        self.weapons[0].reload_ticks = 6;
        // Взрыв ранит каждого бойца, и 60 каждому убили бы весь отряд.
        self.weapons[2].damage = 25;
    }

    /// Оружие вида. `None`: вид безоружен.
    ///
    /// Что номер оружия есть в списке, проверяет `check`.
    pub fn weapon_of(&self, kind: UnitKind) -> Option<&WeaponStats> {
        let WeaponId(number) = self.unit_stats(kind).weapon?;
        match self.weapons.get(number as usize) {
            Some(weapon) => Some(weapon),
            None => panic!("GameData: weapon {number} of {kind:?} is not in the list"),
        }
    }

    /// Полная перезарядка оружия вида в тиках. У безоружного ноль.
    /// У отряда это время целого: сколько ждать данному юниту, говорит
    /// `squad::reload_ticks_of_unit`.
    pub fn reload_ticks_of(&self, kind: UnitKind) -> u32 {
        match self.weapon_of(kind) {
            Some(weapon) => weapon.reload_ticks,
            None => 0,
        }
    }

    /// Полный ремонт модуля у вида в тиках. У кого модулей нет, ноль.
    pub fn repair_ticks_of(&self, kind: UnitKind) -> u32 {
        // Ноль здесь не прячет ошибку: у кого модулей нет, тому чинить нечего.
        self.unit_stats(kind).module_repair_ticks.unwrap_or(0)
    }

    /// Параметры юнита вида `kind`.
    pub fn unit_stats(&self, kind: UnitKind) -> &UnitStats {
        match kind {
            UnitKind::Infantry => &self.infantry,
            UnitKind::Vehicle => &self.vehicle,
            UnitKind::Artillery => &self.artillery,
        }
    }

    /// Годятся ли числа для симуляции. Ошибка это сообщение для человека
    /// на английском: его увидит тот, кто правит файл.
    pub fn check(&self) -> Result<(), String> {
        check_unit("infantry", &self.infantry, self.weapons.len())?;
        check_unit("vehicle", &self.vehicle, self.weapons.len())?;
        check_unit("artillery", &self.artillery, self.weapons.len())?;
        for (number, weapon) in self.weapons.iter().enumerate() {
            if weapon.range <= Fixed::ZERO {
                return Err(format!("weapon {number}: range must be above 0"));
            }
            if weapon.reload_ticks == 0 {
                return Err(format!("weapon {number}: reload must be above 0"));
            }
            // Снизу: слишком медленный снаряд висел бы в мире минутами.
            // Сверху запас: быстрее настоящий снаряд глазом уже не виден.
            if let Some(speed) = weapon.shell_speed
                && (speed < Fixed::ONE || speed > Fixed::from_int(10))
            {
                return Err(format!(
                    "weapon {number}: shell_speed must be from 30 to 300 m/s, or 'instant'"
                ));
            }
            if let Some(lob) = weapon.lob {
                check_lob(number, &lob, weapon)?;
            }
        }
        if self.wreck_ticks == 0 {
            return Err("wreck vehicle: lifetime must be above 0".to_string());
        }
        check_chase("defensive", self.defensive_chase)?;
        check_chase("aggressive", self.aggressive_chase)?;
        Ok(())
    }

    /// Записывает параметры в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Разбор на поля целиком: новый параметр без строки в хеше
        // не скомпилируется (то же в `Unit::hash_into`).
        let GameData {
            infantry,
            vehicle,
            artillery,
            weapons,
            wreck_ticks,
            defensive_chase,
            aggressive_chase,
        } = self;
        hash_unit_stats(infantry, hasher);
        hash_unit_stats(vehicle, hasher);
        hash_unit_stats(artillery, hasher);

        let weapon_count = match u64::try_from(weapons.len()) {
            Ok(count) => count,
            Err(_) => panic!("GameData: weapon count does not fit in u64"),
        };
        hasher.write_u64(weapon_count);
        for weapon in weapons {
            let WeaponStats {
                range,
                reload_ticks,
                damage,
                penetration,
                shell_speed,
                lob,
            } = weapon;
            hasher.write_i64(range.raw());
            hasher.write_u32(*reload_ticks);
            hasher.write_u32(*damage);
            hasher.write_u32(*penetration);
            // Сначала «есть ли снаряд», потом скорость.
            match shell_speed {
                None => hasher.write_u8(0),
                Some(speed) => {
                    hasher.write_u8(1);
                    hasher.write_i64(speed.raw());
                }
            }
            // Так же «навесное ли», потом его числа.
            match lob {
                None => hasher.write_u8(0),
                Some(LobStats {
                    blast_radius,
                    scatter,
                    min_range,
                }) => {
                    hasher.write_u8(1);
                    hasher.write_i64(blast_radius.raw());
                    hasher.write_i64(scatter.raw());
                    hasher.write_i64(min_range.raw());
                }
            }
        }
        hasher.write_u32(*wreck_ticks);
        hasher.write_i64(defensive_chase.raw());
        hasher.write_i64(aggressive_chase.raw());
    }
}

/// Проверяет навесное оружие номер `number`. Верхние границы держат взрыв
/// меньше дальности любого разумного оружия, а поиск задетых дешёвым.
fn check_lob(number: usize, lob: &LobStats, weapon: &WeaponStats) -> Result<(), String> {
    if weapon.shell_speed.is_none() {
        return Err(format!(
            "weapon {number}: blast_radius needs a shell, but shell_speed is 'instant'"
        ));
    }
    let limit = Fixed::from_int(20);
    if lob.blast_radius <= Fixed::ZERO || lob.blast_radius > limit {
        return Err(format!(
            "weapon {number}: blast_radius must be above 0 and at most 20 m"
        ));
    }
    if lob.scatter < Fixed::ZERO || lob.scatter > limit {
        return Err(format!("weapon {number}: scatter must be from 0 to 20 m"));
    }
    // Больше половины: едущий к цели встаёт чуть ближе дальности, и полоса,
    // откуда можно стрелять, стала бы слишком узкой.
    if lob.min_range < Fixed::ZERO || lob.min_range > weapon.range / Fixed::from_int(2) {
        return Err(format!(
            "weapon {number}: min_range must be from 0 to half of the range"
        ));
    }
    Ok(())
}

/// Проверяет предел погони режима `name`. Верхняя граница держит поиск
/// врагов в разумном круге: он тем дороже, чем больше предел.
fn check_chase(name: &str, chase: Fixed) -> Result<(), String> {
    if chase < Fixed::ZERO || chase > Fixed::from_int(100) {
        return Err(format!("stance {name}: chase must be from 0 to 100 m"));
    }
    Ok(())
}

/// Проверяет параметры одного вида; `name` это его имя для сообщения.
fn check_unit(name: &str, stats: &UnitStats, weapon_count: usize) -> Result<(), String> {
    // Не быстрее радиуса юнита за тик: шаг длиннее перепрыгивал бы
    // стены и соседей. 1 единица за тик это 30 м/с.
    if stats.max_speed <= Fixed::ZERO || stats.max_speed > Fixed::ONE {
        return Err(format!(
            "unit {name}: speed must be above 0 and at most 30 m/s"
        ));
    }
    if stats.acceleration <= Fixed::ZERO {
        return Err(format!("unit {name}: acceleration must be above 0"));
    }
    // Границы веса держат точность: доля наложения считается через
    // отношение весов, и совсем малый вес округлился бы до нуля.
    if stats.weight < Fixed::from_ratio(1, 10) || stats.weight > Fixed::from_int(1000) {
        return Err(format!("unit {name}: weight must be from 0.1 to 1000"));
    }
    if stats.max_health == 0 {
        return Err(format!("unit {name}: health must be above 0"));
    }
    if stats.module_repair_ticks == Some(0) {
        return Err(format!(
            "unit {name}: module_repair must be above 0, or 'none'"
        ));
    }
    if let Some(squad) = stats.squad {
        if squad == 0 || squad > MAX_SQUAD {
            return Err(format!(
                "unit {name}: squad must be from 1 to {MAX_SQUAD}, or 'none'"
            ));
        }
        // Иначе здоровье одного бойца было бы дробным.
        if !stats.max_health.is_multiple_of(squad) {
            return Err(format!(
                "unit {name}: health {} cannot be split equally between {squad} soldiers",
                stats.max_health
            ));
        }
    }
    match stats.weapon {
        None => {}
        Some(WeaponId(number)) => {
            // Сравнение в `u64`: в него помещаются оба числа.
            if u64::from(number) >= weapon_count as u64 {
                return Err(format!("unit {name}: there is no weapon {number}"));
            }
        }
    }
    Ok(())
}

/// Записывает в хеш скорость поворота корпуса или башни.
fn hash_turning(turning: &Turning, hasher: &mut StateHasher) {
    match turning {
        Turning::Instant => hasher.write_u8(0),
        Turning::PerTick {
            reach_cos,
            step_cos,
            step_sin,
        } => {
            hasher.write_u8(1);
            hasher.write_i64(reach_cos.raw());
            hasher.write_i64(step_cos.raw());
            hasher.write_i64(step_sin.raw());
        }
    }
}

/// Записывает в хеш параметры одного вида.
fn hash_unit_stats(stats: &UnitStats, hasher: &mut StateHasher) {
    let UnitStats {
        max_speed,
        acceleration,
        turning,
        turret,
        weight,
        weapon,
        max_health,
        armor:
            Armor {
                front,
                side,
                rear,
                top,
            },
        module_repair_ticks,
        squad,
    } = stats;
    hasher.write_i64(max_speed.raw());
    hasher.write_i64(acceleration.raw());
    hash_turning(turning, hasher);
    // Сначала «есть ли башня», потом её поворот.
    match turret {
        None => hasher.write_u8(0),
        Some(turning) => {
            hasher.write_u8(1);
            hash_turning(turning, hasher);
        }
    }
    hasher.write_i64(weight.raw());
    // Сначала «есть ли оружие», потом номер: иначе оружие 0 нельзя было бы
    // отличить от безоружного.
    match weapon {
        None => hasher.write_u8(0),
        Some(WeaponId(number)) => {
            hasher.write_u8(1);
            hasher.write_u32(*number);
        }
    }
    hasher.write_u32(*max_health);
    hasher.write_u32(*front);
    hasher.write_u32(*side);
    hasher.write_u32(*rear);
    hasher.write_u32(*top);
    // Сначала «есть ли модули», потом срок ремонта.
    match module_repair_ticks {
        None => hasher.write_u8(0),
        Some(ticks) => {
            hasher.write_u8(1);
            hasher.write_u32(*ticks);
        }
    }
    // Сначала «отряд ли это», потом его размер.
    match squad {
        None => hasher.write_u8(0),
        Some(squad) => {
            hasher.write_u8(1);
            hasher.write_u32(*squad);
        }
    }
}

/// Применяет команду `SetGameData`: с этого тика мир живёт по новым числам.
pub fn set_game_data(world: &mut World, game_data: GameData) {
    // `replace` кладёт в мир новые параметры и отдаёт прежние: по ним
    // видно, кто был цел.
    let old_data = std::mem::replace(&mut world.game_data, game_data);
    // Предел скорости мог стать меньше. Юнит, который ехал быстрее, сразу
    // едет с новым пределом: торможения в игре пока нет нигде.
    for unit in world.units.iter_mut() {
        let max_speed = world.game_data.unit_stats(unit.kind).max_speed;
        if unit.speed > max_speed {
            unit.speed = max_speed;
        }

        // Целый юнит остаётся целым и при новом пределе здоровья, раненый
        // от правки файла не лечится, но выше предела не остаётся.
        let old_max_health = old_data.unit_stats(unit.kind).max_health;
        let max_health = world.game_data.unit_stats(unit.kind).max_health;
        if unit.health == old_max_health || unit.health > max_health {
            unit.health = max_health;
        }

        // Перезарядка могла стать короче, а оружие пропасть.
        // Здоровье выше уже новое, от него зависит число живых в отряде.
        let reload_ticks = reload_ticks_of_unit(&world.game_data, unit);
        unit.reload_left = unit.reload_left.min(reload_ticks);

        // То же с ремонтом. Вид остался без модулей: чинить нечего.
        let repair_ticks = world.game_data.repair_ticks_of(unit.kind);
        unit.modules.limit_repair(repair_ticks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::squad::soldiers_alive;
    use crate::tick::Tick;
    use crate::vec2::Vec2Fixed;

    /// Правка образцовых параметров для тестов: функция, которая меняет
    /// в них одно число.
    type Edit = fn(&mut GameData);

    fn hash_of(game_data: GameData) -> crate::hash::WorldHash {
        World::with_data(0, Map::new(8, 8), game_data).hash()
    }

    #[test]
    fn reference_data_passes_its_own_check() {
        assert_eq!(GameData::reference().check(), Ok(()));
    }

    #[test]
    fn armored_reference_differs_only_in_armor_penetration_and_modules() {
        let mut data = GameData::reference_with_armor();
        assert_eq!(data.check(), Ok(()));
        let tank = Armor {
            front: 150,
            side: 80,
            rear: 40,
            top: 30,
        };
        assert_eq!(data.vehicle.armor, tank);
        assert_eq!(data.infantry.armor, Armor::NONE);
        assert_eq!(data.weapons[0].penetration, 10);
        assert_eq!(data.weapons[1].penetration, 100);

        assert_eq!(data.vehicle.module_repair_ticks, Some(750));

        data.vehicle.module_repair_ticks = None;
        data.vehicle.armor = Armor::NONE;
        data.weapons[0].penetration = 0;
        data.weapons[1].penetration = 0;

        let howitzer = Armor {
            front: 10,
            side: 10,
            rear: 10,
            top: 10,
        };
        assert_eq!(data.artillery.armor, howitzer);
        assert_eq!(data.artillery.module_repair_ticks, Some(750));
        assert_eq!(data.weapons[2].penetration, 50);
        data.artillery.armor = Armor::NONE;
        data.artillery.module_repair_ticks = None;
        data.weapons[2].penetration = 0;
        assert_eq!(data, GameData::reference());
    }

    #[test]
    fn new_world_has_the_reference_data() {
        let world = World::new(0, Map::new(8, 8));
        assert_eq!(world.game_data, GameData::reference());
    }

    fn some_lob(blast_radius: i32, scatter: i32) -> Option<LobStats> {
        Some(LobStats {
            min_range: Fixed::ZERO,
            blast_radius: Fixed::from_int(blast_radius),
            scatter: Fixed::from_int(scatter),
        })
    }

    /// Навес образцовой гаубицы, но с другой наименьшей дальностью.
    fn lob_with_min_range(min_range: i32) -> Option<LobStats> {
        Some(LobStats {
            blast_radius: Fixed::from_int(5),
            scatter: Fixed::from_int(6),
            min_range: Fixed::from_int(min_range),
        })
    }

    #[test]
    fn hash_depends_on_every_parameter() {
        // Каждая правка трогает ровно одно число образца.
        let edits: [Edit; 50] = [
            |data| data.infantry.max_speed = Fixed::from_ratio(1, 5),
            |data| data.infantry.acceleration = Fixed::from_ratio(1, 5),
            |data| data.infantry.weight = Fixed::from_int(2),
            |data| data.infantry.weapon = None,
            |data| data.infantry.weapon = Some(WeaponId(1)),
            |data| data.infantry.turning = data.vehicle.turning,
            |data| data.vehicle.max_speed = Fixed::from_ratio(1, 5),
            |data| data.vehicle.turning = Turning::Instant,
            |data| data.vehicle.weight = Fixed::from_int(2),
            |data| data.vehicle.turret = None,
            |data| data.vehicle.turret = Some(Turning::Instant),
            |data| data.infantry.turret = data.vehicle.turret,
            |data| data.infantry.max_health = 41,
            |data| data.vehicle.max_health = 41,
            |data| data.weapons[0].range = Fixed::from_int(31),
            |data| data.weapons[0].reload_ticks = 31,
            |data| data.weapons[1].damage = 61,
            |data| data.weapons.push(data.weapons[0]),
            |data| data.weapons[1].shell_speed = Some(Fixed::from_int(5)),
            |data| data.weapons[1].shell_speed = None,
            |data| data.weapons[0].penetration = 1,
            |data| data.weapons[1].penetration = 1,
            |data| data.infantry.armor.front = 1,
            |data| data.infantry.armor.side = 1,
            |data| data.infantry.armor.rear = 1,
            |data| data.vehicle.armor.front = 1,
            |data| data.vehicle.armor.side = 1,
            |data| data.vehicle.armor.rear = 1,
            |data| data.infantry.armor.top = 1,
            |data| data.vehicle.armor.top = 1,
            |data| data.weapons[1].lob = some_lob(5, 6),
            |data| data.weapons[1].lob = some_lob(6, 6),
            |data| data.weapons[1].lob = some_lob(5, 5),
            |data| data.weapons[1].lob = lob_with_min_range(25),
            |data| data.weapons[2].lob = lob_with_min_range(24),
            |data| data.artillery.max_speed = Fixed::from_ratio(1, 6),
            |data| data.artillery.max_health = 151,
            |data| data.artillery.turret = Some(Turning::Instant),
            |data| data.artillery.armor.top = 1,
            |data| data.artillery.weapon = None,
            |data| data.weapons[0].lob = some_lob(5, 6),
            |data| data.infantry.module_repair_ticks = Some(1),
            |data| data.vehicle.module_repair_ticks = Some(1),
            |data| data.vehicle.module_repair_ticks = Some(2),
            |data| data.infantry.squad = Some(2),
            |data| data.infantry.squad = None,
            |data| data.vehicle.squad = Some(1),
            |data| data.wreck_ticks = 1801,
            |data| data.defensive_chase = Fixed::from_int(11),
            |data| data.aggressive_chase = Fixed::from_int(11),
        ];
        let mut hashes = vec![hash_of(GameData::reference())];
        for edit in edits {
            let mut data = GameData::reference();
            edit(&mut data);
            hashes.push(hash_of(data));
        }
        for first in 0..hashes.len() {
            for second in (first + 1)..hashes.len() {
                assert_ne!(hashes[first], hashes[second], "правки {first} и {second}");
            }
        }
    }

    #[test]
    fn bad_numbers_are_named() {
        let cases: [(Edit, &str); 27] = [
            (
                |data| data.infantry.squad = Some(0),
                "infantry: squad must be from 1 to 12",
            ),
            (
                |data| data.infantry.squad = Some(13),
                "infantry: squad must be from 1 to 12",
            ),
            (
                |data| data.infantry.squad = Some(3),
                "infantry: health 40 cannot be split equally between 3 soldiers",
            ),
            (
                |data| data.vehicle.module_repair_ticks = Some(0),
                "vehicle: module_repair",
            ),
            (
                |data| data.infantry.max_speed = Fixed::ZERO,
                "infantry: speed",
            ),
            (
                |data| data.vehicle.max_speed = Fixed::from_ratio(11, 10),
                "vehicle: speed",
            ),
            (
                |data| data.vehicle.acceleration = Fixed::ZERO,
                "vehicle: acceleration",
            ),
            (|data| data.vehicle.weight = Fixed::ZERO, "vehicle: weight"),
            (
                |data| data.infantry.weight = Fixed::from_int(1001),
                "infantry: weight",
            ),
            (
                |data| data.infantry.weapon = Some(WeaponId(3)),
                "no weapon 3",
            ),
            (
                |data| data.weapons[1].range = Fixed::ZERO,
                "weapon 1: range",
            ),
            (|data| data.weapons[0].reload_ticks = 0, "weapon 0: reload"),
            (
                |data| data.weapons[0].shell_speed = Some(Fixed::from_ratio(9, 10)),
                "weapon 0: shell_speed",
            ),
            (
                |data| data.weapons[1].shell_speed = Some(Fixed::from_ratio(101, 10)),
                "weapon 1: shell_speed",
            ),
            (
                |data| data.weapons[0].lob = some_lob(5, 6),
                "weapon 0: blast_radius needs a shell",
            ),
            (
                |data| data.weapons[1].lob = some_lob(0, 6),
                "weapon 1: blast_radius must be",
            ),
            (
                |data| data.weapons[1].lob = some_lob(21, 6),
                "weapon 1: blast_radius must be",
            ),
            (
                |data| data.weapons[1].lob = some_lob(5, -1),
                "weapon 1: scatter must be",
            ),
            (
                |data| data.weapons[1].lob = some_lob(5, 21),
                "weapon 1: scatter must be",
            ),
            (
                |data| data.weapons[2].lob = lob_with_min_range(-1),
                "weapon 2: min_range must be",
            ),
            (
                |data| data.weapons[2].lob = lob_with_min_range(41),
                "weapon 2: min_range must be",
            ),
            (|data| data.artillery.max_health = 0, "artillery: health"),
            (|data| data.infantry.max_health = 0, "infantry: health"),
            (|data| data.vehicle.max_health = 0, "vehicle: health"),
            (|data| data.wreck_ticks = 0, "wreck vehicle: lifetime"),
            (
                |data| data.defensive_chase = Fixed::from_int(-1),
                "stance defensive: chase",
            ),
            (
                |data| data.aggressive_chase = Fixed::from_int(101),
                "stance aggressive: chase",
            ),
        ];
        for (edit, expected) in cases {
            let mut data = GameData::reference();
            edit(&mut data);
            let message = data.check().expect_err(expected);
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn command_changes_the_data_on_its_tick() {
        let mut slow = GameData::reference();
        slow.infantry.max_speed = Fixed::from_ratio(1, 8);

        let mut world = World::new(0, Map::new(32, 32));
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 5));
        let target = Vec2Fixed::from_ints(50, 5);
        world.schedule_command(Tick::ZERO, Command::MoveTo { unit: id, target });
        // `clone`: параметры нужны и команде, и сравнению ниже.
        world.schedule_command(
            Tick::from_raw(2),
            Command::SetGameData(Box::new(slow.clone())),
        );

        world.step();
        world.step();
        assert_eq!(world.game_data, GameData::reference());
        let before = world.units.get(id).expect("юнит создан").position.x;

        // Тик 2: скорость срезана, и шаг этого же тика уже короткий.
        world.step();
        assert_eq!(world.game_data, slow);
        let unit = world.units.get(id).expect("юнит создан");
        assert_eq!(unit.speed, Fixed::from_ratio(1, 8));
        assert!(unit.position.x - before <= Fixed::from_ratio(1, 8));
        assert!(unit.position.x > before);
    }

    /// Здоровье пехотинца, у которого было `before`, после замены
    /// наибольшего здоровья с образцовых 40 на `new_max`.
    fn health_after_new_max(before: u32, new_max: u32) -> u32 {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 5));
        world.units.get_mut(id).expect("юнит создан").health = before;

        let mut data = GameData::reference();
        assert_eq!(data.infantry.max_health, 40);
        data.infantry.max_health = new_max;
        world.schedule_command(Tick::ZERO, Command::SetGameData(Box::new(data)));
        world.step();
        world.units.get(id).expect("юнит создан").health
    }

    #[test]
    fn new_max_health_keeps_whole_units_whole_and_does_not_heal_the_wounded() {
        // Целый остаётся целым в обе стороны.
        assert_eq!(health_after_new_max(40, 100), 100);
        assert_eq!(health_after_new_max(40, 25), 25);
        // Раненый не лечится, но и выше предела не остаётся.
        assert_eq!(health_after_new_max(30, 100), 30);
        assert_eq!(health_after_new_max(30, 25), 25);
        assert_eq!(health_after_new_max(10, 25), 10);
    }

    #[test]
    fn new_squad_size_does_not_touch_the_health() {
        let mut world = World::new(0, Map::new(8, 8));
        let whole = world.units.spawn(Vec2Fixed::from_ints(3, 3));
        let wounded = world.units.spawn(Vec2Fixed::from_ints(9, 9));
        world.units.get_mut(wounded).expect("юнит создан").health = 11;

        let mut data = GameData::reference();
        data.infantry.squad = Some(4);
        world.schedule_command(Tick::ZERO, Command::SetGameData(Box::new(data)));
        world.step();
        for (id, health, alive) in [(whole, 40, 4), (wounded, 11, 2)] {
            let unit = world.units.get(id).expect("юнит создан");
            assert_eq!(unit.health, health);
            let stats = world.game_data.unit_stats(unit.kind);
            assert_eq!(soldiers_alive(stats, unit.health), Some(alive));
        }
    }

    /// Остаток перезарядки техники, у которой было 100 тиков, после правки
    /// параметров. Шаг мира сам отнимает ещё один тик.
    fn reload_left_after(edit: Edit) -> u32 {
        let mut world = World::new(0, Map::new(8, 8));
        let position = Vec2Fixed::from_ints(5, 5);
        let id = world.units.spawn_kind(position, UnitKind::Vehicle);
        world.units.get_mut(id).expect("юнит создан").reload_left = 100;
        let mut data = GameData::reference();
        edit(&mut data);
        world.schedule_command(Tick::ZERO, Command::SetGameData(Box::new(data)));
        world.step();
        world.units.get(id).expect("юнит создан").reload_left
    }

    #[test]
    fn new_reload_time_cuts_the_remaining_wait() {
        assert_eq!(
            reload_left_after(|data| data.weapons[1].reload_ticks = 500),
            99
        );
        assert_eq!(
            reload_left_after(|data| data.weapons[1].reload_ticks = 20),
            19
        );
        assert_eq!(reload_left_after(|data| data.vehicle.weapon = None), 0);
    }

    #[test]
    fn queued_data_is_hashed_and_dumped() {
        let mut quiet = World::new(0, Map::new(8, 8));
        let mut waiting = World::new(0, Map::new(8, 8));
        let command = Command::SetGameData(Box::new(GameData::reference()));
        waiting.schedule_command(Tick::from_raw(3), command);
        assert_ne!(quiet.hash(), waiting.hash());
        assert!(crate::world_dump::world_dump(&waiting).contains("  tick 3: set game data\n"));

        // Те же самые параметры мира не меняют.
        for _ in 0..4 {
            quiet.step();
            waiting.step();
        }
        assert_eq!(quiet.hash(), waiting.hash());
    }

    // Проверка инвариантов в `step()` есть только в отладочной сборке.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "bad game data: unit vehicle: weight")]
    fn bad_data_in_the_world_is_a_panic() {
        let mut data = GameData::reference();
        data.vehicle.weight = Fixed::ZERO;
        let mut world = World::new(0, Map::new(8, 8));
        world.schedule_command(Tick::ZERO, Command::SetGameData(Box::new(data)));
        world.step();
    }
}
