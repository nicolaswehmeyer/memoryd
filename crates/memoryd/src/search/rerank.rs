//! Lets a model of the caller order what was found.

use super::{Found, Item, Query, Reading};
use crate::hooks::check_count;
use crate::{Error, Reranker, Result, vectors};

/// Puts the first `depth` passages into the order of the model.
pub(super) fn rerank(
    readings: &[Reading<'_>],
    found: &mut [Found],
    query: &Query,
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
    // Each passage together with the phrasing that found it.
    for (phrasing, asked) in query.asked().enumerate() {
        let is_its = |found: &Found| found.phrasing == phrasing;
        let own = best.iter().zip(&texts).filter(|(found, _)| is_its(found));
        let own: Vec<String> = own.map(|(_, text)| text.clone()).collect();
        if own.is_empty() {
            continue;
        }
        let scores = reranker.score(asked.text, &own).map_err(Error::Model)?;
        check_count("scores", scores.len(), own.len())?;
        if scores.iter().any(|score| score.is_nan()) {
            return Err(Error::Model("a score is not a number".into()));
        }
        let found = best.iter_mut().filter(|found| is_its(found));
        for (found, score) in found.zip(scores) {
            found.scores.reranked = Some(score);
        }
    }
    // Stable, and those without a score come after all others.
    found.sort_by(|a, b| match (a.scores.reranked, b.scores.reranked) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    Ok(())
}
