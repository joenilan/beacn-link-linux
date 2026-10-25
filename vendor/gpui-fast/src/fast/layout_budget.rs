// Jawjack: bound inactive list layout caching by the current layout tree.
//! Choose the newest inactive nodes under a count budget, independent of map order.

pub(crate) struct LingerBudget {
    cutoff_age: u64,
    boundary_remaining: usize,
}

impl LingerBudget {
    pub(crate) fn new(counts_by_age: &[usize], mut budget: usize) -> Self {
        for (age, count) in counts_by_age.iter().copied().enumerate() {
            if count > budget {
                return Self {
                    cutoff_age: age as u64,
                    boundary_remaining: budget,
                };
            }
            budget -= count;
        }
        Self {
            cutoff_age: counts_by_age.len() as u64,
            boundary_remaining: 0,
        }
    }

    pub(crate) fn keep(&mut self, age: u64) -> bool {
        if age < self.cutoff_age {
            true
        } else if age == self.cutoff_age && self.boundary_remaining > 0 {
            self.boundary_remaining -= 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LingerBudget;

    #[test]
    fn keeps_newer_nodes_even_when_old_nodes_are_visited_first() {
        let mut budget = LingerBudget::new(&[0, 2, 3, 4], 4);
        assert!(!budget.keep(3));
        assert!(budget.keep(2));
        assert!(budget.keep(1));
        assert!(budget.keep(2));
        assert!(!budget.keep(2));
        assert!(budget.keep(1));
    }

    #[test]
    fn budget_limits_every_traversal_order_and_preserves_all_younger_nodes() {
        let ages = [1, 1, 2, 2, 2, 3, 3, 3, 3];
        for limit in 0..=ages.len() {
            for rotation in 0..ages.len() {
                let mut budget = LingerBudget::new(&[0, 2, 3, 4], limit);
                let kept: Vec<_> = ages[rotation..]
                    .iter()
                    .chain(&ages[..rotation])
                    .copied()
                    .filter(|age| budget.keep(*age))
                    .collect();
                assert_eq!(kept.len(), limit);
                let mut expected = ages.to_vec();
                expected.sort_unstable();
                let mut actual = kept;
                actual.sort_unstable();
                assert_eq!(actual, expected[..limit]);
            }
        }
    }

    #[test]
    fn unused_budget_does_not_extend_the_age_limit() {
        let mut budget = LingerBudget::new(&[0, 2, 0, 1], 100);
        assert!(budget.keep(1));
        assert!(budget.keep(3));
        assert!(!budget.keep(4));
        assert!(!budget.keep(u64::MAX));
    }
}
