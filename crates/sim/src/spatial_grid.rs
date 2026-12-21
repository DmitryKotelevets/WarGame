//! Пространственная сетка: кто стоит рядом с точкой.
//!
//! Столкновениям, избеганию и выбору цели нужен один и тот же вопрос:
//! «какие юниты не дальше R от этой точки». Перебирать ради него всех
//! юнитов мира дорого, когда вопрос задаёт каждый юнит каждый тик.
//!
//! Сетка делит карту на крупные квадратные ячейки, «корзины», и про
//! каждую помнит, кто в ней стоит. Запрос смотрит только в корзины,
//! которые задевает круг, и уже в них проверяет расстояние точно.
//!
//! Сетка это снимок: она строится заново из позиций всех юнитов
//! (`build`) и после этого за миром не следит. Позиции юнитов записаны
//! в ней самой, поэтому ответ описывает мир на момент постройки, даже
//! если юниты с тех пор сдвинулись. Обновления по одному юниту нет
//! намеренно: пересборка на сотнях юнитов дешёвая, а устаревших записей
//! при ней не бывает.
//!
//! Ответ на запрос отсортирован по номеру ячейки юнита. Поэтому он
//! не зависит от размера корзины и от порядка обхода корзин: размер
//! можно подбирать по замеру, не меняя ход игры.
//!
//! Юниты вне карты пока разрешены (временное правило из шага 4.9).
//! Такой юнит кладётся в ближайшую крайнюю корзину.
//!
//! Сетку строит `World::step()`, дважды за тик: до движения для
//! избегания (`avoidance.rs`) и после движения для столкновений
//! (`collision.rs`). В `World` она не лежит: это снимок на время шага,
//! а не состояние мира, и в хеш он не входит.

use crate::fixed::Fixed;
use crate::map::{CELL_SIZE, Map};
use crate::unit::UnitId;
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;

/// Сторона корзины в единицах мира: 8 метров, то есть 4 на 4 клетки
/// карты. Выбрана замером тика на 300 юнитах (шаг 6.7, решение № 63):
/// при 4 движение медленнее на 7-8%, при 16 так же, но пустой тик
/// медленнее на 15%, при 32 пустой тик вдвое дольше. На ответы запросов
/// число не влияет, только на скорость.
pub const BUCKET_SIZE: i32 = 8;

/// Запись о юните в корзине: кто и где стоял, когда сетку строили.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct GridEntry {
    id: UnitId,
    position: Vec2Fixed,
}

/// Снимок расположения юнитов, разложенный по корзинам.
pub struct SpatialGrid {
    /// Сколько корзин по оси x и по оси y. Не меньше одной.
    size_x: u32,
    size_y: u32,
    /// Корзины рядами, как клетки карты: номер корзины `y * size_x + x`.
    buckets: Vec<Vec<GridEntry>>,
}

impl SpatialGrid {
    /// Строит сетку по карте и нынешним позициям всех юнитов.
    ///
    /// Юниты, отмеченные на удаление, в сетку входят: до конца шага
    /// они в мире есть.
    pub fn build(map: &Map, units: &UnitStore) -> SpatialGrid {
        let size_x = bucket_count(map.size_x());
        let size_y = bucket_count(map.size_y());

        // Пустой список на каждую корзину.
        let mut buckets: Vec<Vec<GridEntry>> = Vec::new();
        for _ in 0..(size_x as usize * size_y as usize) {
            buckets.push(Vec::new());
        }

        let mut grid = SpatialGrid {
            size_x,
            size_y,
            buckets,
        };
        for unit in units.iter() {
            let x = bucket_number(unit.position.x, size_x);
            let y = bucket_number(unit.position.y, size_y);
            let index = grid.bucket_index(x, y);
            grid.buckets[index].push(GridEntry {
                id: unit.id,
                position: unit.position,
            });
        }
        grid
    }

    /// Юниты, стоявшие не дальше `radius` от точки `center`, когда сетку
    /// строили. Граница входит: юнит ровно на расстоянии `radius`
    /// в ответе есть. Ответ отсортирован по номеру ячейки юнита.
    ///
    /// Юнит, который сам задаёт вопрос, тоже попадает в ответ, если стоит
    /// в круге: отбросить себя должен вызывающий.
    ///
    /// Отрицательный радиус это паника.
    pub fn units_in_radius(&self, center: Vec2Fixed, radius: Fixed) -> Vec<UnitId> {
        if radius < Fixed::ZERO {
            panic!("SpatialGrid::units_in_radius: negative radius {radius:?}");
        }

        // Корзины, которые задевает квадрат вокруг круга. Номера прижаты
        // к краям сетки так же, как у юнитов при постройке, поэтому юнит
        // вне карты лежит в одной из просмотренных корзин.
        let first_x = bucket_number(center.x - radius, self.size_x);
        let last_x = bucket_number(center.x + radius, self.size_x);
        let first_y = bucket_number(center.y - radius, self.size_y);
        let last_y = bucket_number(center.y + radius, self.size_y);

        // Сравниваются квадраты расстояний: так не нужен корень.
        let radius_squared = radius * radius;

        let mut found = Vec::new();
        for y in first_y..=last_y {
            for x in first_x..=last_x {
                for entry in &self.buckets[self.bucket_index(x, y)] {
                    let offset = entry.position - center;
                    if offset.length_squared() <= radius_squared {
                        found.push(entry.id);
                    }
                }
            }
        }

        // Порядок корзин зависит от их размера, а ответ от него зависеть
        // не должен: сортируем по номеру ячейки юнита. Двух юнитов
        // с одним номером в мире не бывает, так что порядок однозначен.
        found.sort_by_key(|id| id.index);
        found
    }

    /// Место корзины (x, y) в списке `buckets`.
    fn bucket_index(&self, x: u32, y: u32) -> usize {
        y as usize * self.size_x as usize + x as usize
    }
}

/// Сколько корзин нужно на `cells` клеток карты вдоль одной оси:
/// длина карты, делённая на сторону корзины, с округлением вверх.
/// Не меньше одной, чтобы было куда положить юнита.
fn bucket_count(cells: u32) -> u32 {
    // Размер карты не больше `MAX_MAP_SIZE` (1024), поэтому всё
    // помещается в `u32` с большим запасом.
    let length = cells * CELL_SIZE as u32;
    let count = length.div_ceil(BUCKET_SIZE as u32);
    if count == 0 { 1 } else { count }
}

/// Номер корзины вдоль одной оси для координаты мира, прижатый
/// к границам сетки: всё, что левее (ниже) карты, относится к корзине 0,
/// всё, что правее (выше), к последней.
fn bucket_number(coordinate: Fixed, count: u32) -> u32 {
    // Округление вниз и деление с округлением вниз, как у номера клетки
    // в `map.rs`: обычное `/` дало бы для −1 корзину 0 вместо −1.
    let number = coordinate.floor_to_int().div_euclid(i64::from(BUCKET_SIZE));
    if number < 0 {
        return 0;
    }
    let last = count - 1;
    match u32::try_from(number) {
        Ok(number) if number < last => number,
        // Больше последнего номера или вовсе не помещается в `u32`.
        Ok(_) | Err(_) => last,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_maps::random_map;
    use proptest::prelude::*;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn radius(value: i32) -> Fixed {
        Fixed::from_int(value)
    }

    /// Точка с координатами в четвертях единицы: `quarters(5, -2)` это
    /// (1,25; -0,5). Четверть записывается в `Fixed` точно.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    /// Номера ячеек найденных юнитов: так ответ короче сравнивать.
    fn indices(found: &[UnitId]) -> Vec<u32> {
        let mut indices = Vec::new();
        for id in found {
            indices.push(id.index);
        }
        indices
    }

    /// Хранилище с юнитами в заданных точках; номера ячеек идут
    /// по порядку точек: 0, 1, 2...
    fn units_at(positions: &[Vec2Fixed]) -> UnitStore {
        let mut units = UnitStore::new();
        for position in positions {
            units.spawn(*position);
        }
        units
    }

    /// Тот же ответ простым перебором всех юнитов, без корзин.
    fn brute_force(units: &UnitStore, center: Vec2Fixed, radius: Fixed) -> Vec<UnitId> {
        let mut found = Vec::new();
        // Хранилище отдаёт юнитов по порядку ячеек, поэтому список уже
        // отсортирован по `index`.
        for unit in units.iter() {
            if (unit.position - center).length_squared() <= radius * radius {
                found.push(unit.id);
            }
        }
        found
    }

    #[test]
    fn empty_world_gives_nothing() {
        let grid = SpatialGrid::build(&Map::new(16, 16), &UnitStore::new());
        assert_eq!(grid.units_in_radius(point(5, 5), radius(100)), Vec::new());
    }

    #[test]
    fn one_unit_is_found_near_and_not_found_far() {
        let units = units_at(&[point(5, 5)]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(indices(&grid.units_in_radius(point(6, 5), radius(2))), [0]);
        assert_eq!(indices(&grid.units_in_radius(point(20, 20), radius(2))), []);
    }

    #[test]
    fn found_id_carries_the_generation() {
        let units = units_at(&[point(5, 5)]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(
            grid.units_in_radius(point(5, 5), radius(1)),
            vec![UnitId {
                index: 0,
                generation: 0
            }]
        );
    }

    #[test]
    fn unit_exactly_on_the_border_is_inside() {
        // Юнит в (8, 9), центр в (5, 5): катеты 3 и 4, расстояние ровно 5.
        let units = units_at(&[point(8, 9)]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(indices(&grid.units_in_radius(point(5, 5), radius(5))), [0]);
        // Радиус на четверть меньше: уже снаружи.
        let smaller = Fixed::from_ratio(19, 4);
        assert_eq!(indices(&grid.units_in_radius(point(5, 5), smaller)), []);
        // По прямой то же самое.
        assert_eq!(indices(&grid.units_in_radius(point(8, 4), radius(5))), [0]);
        assert_eq!(indices(&grid.units_in_radius(point(8, 4), smaller)), []);
    }

    #[test]
    fn zero_radius_finds_only_units_at_the_centre() {
        let units = units_at(&[point(5, 5), quarters(21, 20), point(5, 5)]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(
            indices(&grid.units_in_radius(point(5, 5), Fixed::ZERO)),
            [0, 2]
        );
    }

    #[test]
    fn neighbours_are_found_across_bucket_borders() {
        // Граница корзин проходит по x = 8 и по y = 8.
        let units = units_at(&[
            point(7, 7),  // 0: корзина (0, 0)
            point(9, 7),  // 1: корзина (1, 0), рядом с юнитом 0
            point(7, 9),  // 2: корзина (0, 1), рядом с юнитом 0
            point(9, 9),  // 3: корзина (1, 1), по диагонали от юнита 0
            point(1, 1),  // 4: та же корзина, что у 0, но далеко
            point(20, 7), // 5: через одну корзину
        ]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);

        // Радиус 2: соседи через границу по сторонам. До юнита 3
        // по диагонали корень из 8, это больше 2.
        assert_eq!(
            indices(&grid.units_in_radius(point(7, 7), radius(2))),
            [0, 1, 2]
        );
        // Радиус 3 достаёт и диагонального соседа.
        assert_eq!(
            indices(&grid.units_in_radius(point(7, 7), radius(3))),
            [0, 1, 2, 3]
        );
        // Радиус 13 достаёт юнит через корзину и дальний угол своей.
        assert_eq!(
            indices(&grid.units_in_radius(point(7, 7), radius(13))),
            [0, 1, 2, 3, 4, 5]
        );
    }

    #[test]
    fn radius_larger_than_the_map_finds_everyone() {
        let units = units_at(&[point(1, 1), point(30, 2), point(3, 30), point(31, 31)]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(
            indices(&grid.units_in_radius(point(16, 16), radius(1000))),
            [0, 1, 2, 3]
        );
    }

    #[test]
    fn answer_is_sorted_by_unit_index() {
        // Юниты созданы в порядке, обратном порядку корзин: первый стоит
        // в последней корзине.
        let units = units_at(&[
            point(30, 30),
            point(1, 30),
            point(30, 1),
            point(1, 1),
            point(15, 15),
        ]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(
            indices(&grid.units_in_radius(point(16, 16), radius(100))),
            [0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn units_outside_the_map_are_found() {
        // Карта 16 на 16 клеток это 32 на 32 единицы.
        let units = units_at(&[
            point(-5, 6),    // 0: левее карты
            point(40, 10),   // 1: правее
            point(10, 50),   // 2: выше
            point(10, -20),  // 3: ниже
            point(-30, -30), // 4: за углом
        ]);
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);

        assert_eq!(indices(&grid.units_in_radius(point(-5, 5), radius(2))), [0]);
        assert_eq!(
            indices(&grid.units_in_radius(point(41, 10), radius(2))),
            [1]
        );
        assert_eq!(
            indices(&grid.units_in_radius(point(10, 49), radius(2))),
            [2]
        );
        assert_eq!(
            indices(&grid.units_in_radius(point(10, -21), radius(2))),
            [3]
        );
        assert_eq!(
            indices(&grid.units_in_radius(point(-29, -29), radius(2))),
            [4]
        );
        // Запрос изнутри карты, достающий наружу.
        assert_eq!(indices(&grid.units_in_radius(point(1, 6), radius(6))), [0]);
        // Юнит далеко за краем не находится запросом у края, хотя лежит
        // в крайней корзине.
        assert_eq!(indices(&grid.units_in_radius(point(1, 1), radius(5))), []);
    }

    #[test]
    fn map_that_is_not_a_whole_number_of_buckets() {
        // 5 на 3 клетки это 10 на 6 единиц: вторая корзина по x неполная,
        // по y корзина одна и тоже неполная.
        let units = units_at(&[point(1, 1), point(9, 5), point(9, 1)]);
        let grid = SpatialGrid::build(&Map::new(5, 3), &units);
        assert_eq!(indices(&grid.units_in_radius(point(9, 4), radius(1))), [1]);
        assert_eq!(
            indices(&grid.units_in_radius(point(9, 3), radius(2))),
            [1, 2]
        );
        assert_eq!(
            indices(&grid.units_in_radius(point(5, 3), radius(10))),
            [0, 1, 2]
        );
    }

    #[test]
    fn map_smaller_than_one_bucket() {
        let units = units_at(&[point(1, 1)]);
        let grid = SpatialGrid::build(&Map::new(1, 1), &units);
        assert_eq!(indices(&grid.units_in_radius(point(1, 1), radius(1))), [0]);
    }

    #[test]
    fn grid_is_a_snapshot_of_the_moment_it_was_built() {
        let mut units = units_at(&[point(5, 5), point(6, 5)]);
        let old_grid = SpatialGrid::build(&Map::new(16, 16), &units);

        // Первый юнит удалён, второй уехал, в освободившуюся ячейку
        // пришёл новый юнит.
        let first = UnitId {
            index: 0,
            generation: 0,
        };
        let second = UnitId {
            index: 1,
            generation: 0,
        };
        units.mark_for_removal(first);
        units.remove_marked();
        units.get_mut(second).expect("юнит есть").position = point(25, 25);
        let newcomer = units.spawn(point(5, 6));

        // Старая сетка отвечает о прошлом.
        assert_eq!(
            old_grid.units_in_radius(point(5, 5), radius(2)),
            vec![first, second]
        );
        // Новая о настоящем: удалённого нет, уехавший в другом месте,
        // в ячейке 0 новый жилец с новым поколением.
        let new_grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(
            new_grid.units_in_radius(point(5, 5), radius(2)),
            vec![newcomer]
        );
        assert_eq!(newcomer.generation, 1);
        assert_eq!(
            new_grid.units_in_radius(point(25, 25), radius(1)),
            vec![second]
        );
    }

    #[test]
    fn unit_marked_for_removal_is_still_in_the_grid() {
        let mut units = units_at(&[point(5, 5)]);
        units.mark_for_removal(UnitId {
            index: 0,
            generation: 0,
        });
        let grid = SpatialGrid::build(&Map::new(16, 16), &units);
        assert_eq!(indices(&grid.units_in_radius(point(5, 5), radius(1))), [0]);
    }

    #[test]
    #[should_panic(expected = "SpatialGrid::units_in_radius: negative radius")]
    fn negative_radius_is_a_panic() {
        let grid = SpatialGrid::build(&Map::new(16, 16), &UnitStore::new());
        grid.units_in_radius(point(5, 5), radius(-1));
    }

    proptest! {
        /// На случайной карте со случайно расставленными юнитами сетка
        /// отвечает то же, что простой перебор.
        #[test]
        fn grid_answers_like_brute_force(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            // Координаты в четвертях единицы, от -10 до 40: карта не шире
            // 24 единиц, так что часть юнитов стоит вне её.
            positions in prop::collection::vec((-40i32..160, -40i32..160), 0..40),
            center in (-60i32..180, -60i32..180),
            // Радиус в четвертях, от 0 до 30 единиц.
            radius_quarters in 0i32..120,
        ) {
            // Стены сетке безразличны: карта нужна только размерами.
            let map = random_map(size_x, size_y, &[9; 144]);
            let mut units = UnitStore::new();
            for (x, y) in &positions {
                units.spawn(quarters(*x, *y));
            }
            let center = quarters(center.0, center.1);
            let radius = Fixed::from_ratio(radius_quarters, 4);

            let grid = SpatialGrid::build(&map, &units);
            prop_assert_eq!(
                grid.units_in_radius(center, radius),
                brute_force(&units, center, radius)
            );
        }
    }
}
