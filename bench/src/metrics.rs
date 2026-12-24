//! Retrieval metrics for one question and their means.

use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;

use crate::data::{Question, TurnId};

/// Depths recall is measured at.
pub const DEPTHS: [usize; 4] = [1, 3, 5, 10];
/// Depth of the ranking that is asked for. Reciprocal ranks beyond it count as 0.
pub const RANKING_DEPTH: usize = 50;
const NDCG_DEPTH: usize = 10;

/// Named values of one question or their means.
pub type Metrics = BTreeMap<String, f64>;

/// One result of a search; `turn` is `None` for a result that is no turn, such as an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranked {
    pub turn: Option<TurnId>,
    pub chars: usize,
}

/// Recall, reciprocal rank and nDCG of a ranking, for turns and for sessions. Empty without gold evidence.
pub fn ranking(question: &Question, ranked: &[Ranked]) -> Metrics {
    let mut metrics = Metrics::new();
    if question.gold_turns.is_empty() {
        return metrics;
    }
    let turns: Vec<_> = ranked.iter().map(|result| result.turn).collect();
    let sessions: Vec<_> = turns.iter().map(|turn| turn.map(|id| id.session)).collect();
    level(&mut metrics, "turn", &distinct(turns), &question.gold_turns);
    level(
        &mut metrics,
        "session",
        &distinct(sessions),
        &question.gold_sessions,
    );
    metrics
}

/// What reached the caller in a search with a budget. The names start with `mode`.
pub fn delivered(question: &Question, ranked: &[Ranked], mode: &str) -> Metrics {
    let chars: usize = ranked.iter().map(|result| result.chars).sum();
    let mut metrics = Metrics::from([
        (format!("{mode}.chars"), chars as f64),
        (format!("{mode}.results"), ranked.len() as f64),
        (format!("{mode}.nothing"), flag(ranked.is_empty())),
    ]);
    if !question.gold_turns.is_empty() {
        let turns: Vec<_> = ranked.iter().map(|result| result.turn).collect();
        let recall = Recall::of(&turns, &question.gold_turns);
        recall.store(&mut metrics, &format!("{mode}.turn"), "");
    }
    metrics
}

pub fn flag(value: bool) -> f64 {
    f64::from(u8::from(value))
}

/// Keeps the first of equal items. Results without an item stay and take up a rank.
fn distinct<T: Copy + Eq + Hash>(ranked: Vec<Option<T>>) -> Vec<Option<T>> {
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter(|item| item.is_none_or(|item| seen.insert(item)))
        .collect()
}

fn level<T: Copy + Eq>(metrics: &mut Metrics, name: &str, ranked: &[Option<T>], gold: &[T]) {
    let is_gold = |item: &Option<T>| item.is_some_and(|item| gold.contains(&item));
    for depth in DEPTHS {
        let recall = Recall::of(&ranked[..depth.min(ranked.len())], gold);
        recall.store(metrics, name, &format!("@{depth}"));
    }
    let first = ranked.iter().position(is_gold);
    metrics.insert(
        format!("{name}.mrr"),
        first.map_or(0.0, |place| 1.0 / (place + 1) as f64),
    );
    let discount = |place: usize| 1.0 / ((place + 2) as f64).log2();
    let gain: f64 = ranked
        .iter()
        .take(NDCG_DEPTH)
        .enumerate()
        .filter(|(_, item)| is_gold(item))
        .map(|(place, _)| discount(place))
        .sum();
    let ideal: f64 = (0..gold.len().min(NDCG_DEPTH)).map(discount).sum();
    metrics.insert(format!("{name}.ndcg@{NDCG_DEPTH}"), gain / ideal);
}

struct Recall {
    found: usize,
    of: usize,
}

impl Recall {
    fn of<T: Copy + Eq>(ranked: &[Option<T>], gold: &[T]) -> Self {
        let found = gold
            .iter()
            .filter(|item| ranked.contains(&Some(**item)))
            .count();
        Self {
            found,
            of: gold.len(),
        }
    }

    /// Whether any and all of the evidence was found, and which share of it.
    fn store(&self, metrics: &mut Metrics, name: &str, depth: &str) {
        let share = self.found as f64 / self.of as f64;
        let mut insert = |kind: &str, value: f64| {
            metrics.insert(format!("{name}.{kind}{depth}"), value);
        };
        insert("any", flag(self.found > 0));
        insert("all", flag(self.found == self.of));
        insert("share", share);
    }
}

/// The mean of every value over the questions that have it.
pub fn means<'a>(questions: impl IntoIterator<Item = &'a Metrics>) -> Metrics {
    let mut sums: BTreeMap<&str, (f64, usize)> = BTreeMap::new();
    for metrics in questions {
        for (name, value) in metrics {
            let (sum, count) = sums.entry(name).or_default();
            *sum += value;
            *count += 1;
        }
    }
    sums.into_iter()
        .map(|(name, (sum, count))| (name.to_owned(), sum / count as f64))
        .collect()
}

/// The value below which a share `p` of the sorted values lies (nearest rank).
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted
        .get(rank.clamp(1, sorted.len().max(1)) - 1)
        .copied()
        .unwrap_or(0.0)
}

/// Mean and 95% interval of paired differences, by a bootstrap over the questions with a fixed seed.
pub fn paired_difference(differences: &[f64]) -> [f64; 3] {
    const ROUNDS: usize = 10_000;
    let count = differences.len();
    if count == 0 {
        return [0.0; 3];
    }
    let mut random = Random::new(1);
    let mut resampled: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let sum: f64 = (0..count).map(|_| differences[random.below(count)]).sum();
            sum / count as f64
        })
        .collect();
    resampled.sort_by(f64::total_cmp);
    [
        differences.iter().sum::<f64>() / count as f64,
        percentile(&resampled, 0.025),
        percentile(&resampled, 0.975),
    ]
}

/// `SplitMix64`: small, seeded and the same on every platform.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Between 0 and 1.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    pub fn below(&mut self, limit: usize) -> usize {
        ((self.unit() * limit as f64) as usize).min(limit - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(session: usize, turn: usize) -> TurnId {
        TurnId { session, turn }
    }

    fn ranked(turns: &[Option<TurnId>]) -> Vec<Ranked> {
        turns
            .iter()
            .map(|&turn| Ranked { turn, chars: 10 })
            .collect()
    }

    fn question(gold: &[TurnId]) -> Question {
        let mut sessions: Vec<_> = gold.iter().map(|turn| turn.session).collect();
        sessions.dedup();
        Question {
            id: String::new(),
            kind: String::new(),
            text: String::new(),
            answer: String::new(),
            time: memoryd::Timestamp::now(),
            answerable: true,
            gold_turns: gold.to_vec(),
            gold_sessions: sessions,
        }
    }

    fn close(metrics: &Metrics, name: &str, expected: f64) {
        let found = metrics[name];
        assert!(
            (found - expected).abs() < 1e-9,
            "{name}: {found}, not {expected}"
        );
    }

    #[test]
    fn a_ranking_worked_out_by_hand() {
        // Gold turns at ranks 2 and 4, a third one is missing. Sessions in order: 5, 1, 2.
        let gold = [turn(1, 0), turn(2, 3), turn(3, 0)];
        let list = [
            Some(turn(5, 0)),
            Some(turn(1, 0)),
            Some(turn(1, 1)),
            Some(turn(2, 3)),
        ];
        let metrics = ranking(&question(&gold), &ranked(&list));
        close(&metrics, "turn.any@1", 0.0);
        close(&metrics, "turn.any@3", 1.0);
        close(&metrics, "turn.share@3", 1.0 / 3.0);
        close(&metrics, "turn.share@5", 2.0 / 3.0);
        close(&metrics, "turn.all@10", 0.0);
        close(&metrics, "turn.mrr", 0.5);
        // (1/log2(3) + 1/log2(5)) / (1 + 1/log2(3) + 1/log2(4))
        close(&metrics, "turn.ndcg@10", 0.498_189_257_466_412_85);
        close(&metrics, "session.share@3", 2.0 / 3.0);
        close(&metrics, "session.mrr", 0.5);
    }

    #[test]
    fn a_result_that_is_no_turn_takes_up_a_rank() {
        let list = ranked(&[None, None, Some(turn(0, 0))]);
        let metrics = ranking(&question(&[turn(0, 0)]), &list);
        close(&metrics, "turn.any@1", 0.0);
        close(&metrics, "turn.mrr", 1.0 / 3.0);
        close(&metrics, "session.mrr", 1.0 / 3.0);
    }

    #[test]
    fn nothing_found_is_zero_and_no_gold_is_no_value() {
        let metrics = ranking(&question(&[turn(0, 0)]), &[]);
        close(&metrics, "turn.ndcg@10", 0.0);
        close(&metrics, "session.any@10", 0.0);
        assert!(ranking(&question(&[]), &[]).is_empty());
        let metrics = delivered(&question(&[]), &[], "ask");
        close(&metrics, "ask.nothing", 1.0);
        assert!(!metrics.contains_key("ask.turn.any"));
    }

    #[test]
    fn means_are_over_the_questions_with_a_value() {
        let one = Metrics::from([("a".to_owned(), 1.0), ("b".to_owned(), 4.0)]);
        let two = Metrics::from([("a".to_owned(), 0.0)]);
        let means = means([&one, &two]);
        close(&means, "a", 0.5);
        close(&means, "b", 4.0);
    }

    #[test]
    fn percentiles_are_measured_values() {
        let values: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile(&values, 0.5), 10.0);
        assert_eq!(percentile(&values, 0.95), 19.0);
        assert_eq!(percentile(&[7.0], 0.99), 7.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn the_interval_of_a_constant_difference_is_that_difference() {
        assert_eq!(paired_difference(&[0.25; 40]), [0.25; 3]);
        let [mean, low, high] = paired_difference(&[0.0, 1.0, 0.0, 1.0]);
        assert!(low < mean && mean < high);
        assert_eq!(mean, 0.5);
    }
}
