//! Lets a model of the caller order what was found.

use super::{Found, Item, Reading};
use crate::hooks::check_count;
use crate::{Error, Reranker, Result, vectors};

/// Puts the first `depth` passages into the order of the model.
pub(super) fn rerank(
    readings: &[Reading<'_>],
    found: &mut [Found],
    query: &str,
    reranker: &dyn Reranker,
    depth: usize,
) -> Result<()> {
    let is_passage = |found: &&mut Found| matches!(found.item, Item::Passage(_));
    let mut best: Vec<&mut Found> = found.iter_mut().filter(is_passage).take(depth).collect();
    let mut texts = Vec::new();
    for found in &best {
        if let Item::Passage(candidate) = &found.item {
            texts.push(vectors::with_context(
                candidate.author.as_deref(),
                candidate.title.as_deref(),
                &candidate.heading,
                &candidate.text(readings[found.store].connection)?,
            ));
        }
    }
    if texts.is_empty() {
        return Ok(());
    }
    let scores = reranker.score(query, &texts).map_err(Error::Model)?;
    check_count("scores", scores.len(), texts.len())?;
    if scores.iter().any(|score| score.is_nan()) {
        return Err(Error::Model("a score is not a number".into()));
    }
    for (found, score) in best.iter_mut().zip(scores) {
        found.scores.reranked = Some(score);
    }
    // Stable, and those without a score come after all others.
    found.sort_by(|a, b| match (a.scores.reranked, b.scores.reranked) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    Ok(())
}
