//! How likely a passage is what was asked for.
//!
//! A logistic function of the evidence, and of the similarity where the store says what similar means for its model:
//!
//! ```text
//! confidence = min(0.5, 1 / (1 + e^-x))
//! x = -5.0 + 5.2 * evidence                             by words
//! x = -5.3 + 4.2 * evidence + 1.45 * likeness           with vectors and a threshold
//! likeness = (similarity - average) / (threshold - average), from 0 on
//! ```
//!
//! `average` is the mean similarity of the question to everything that was searched. The factors are the means of two
//! fits, one for each public benchmark, on their development halves. Each fit describes the other benchmark about as well
//! as its own up to one half. Above that the function promises more than it keeps, hence the limit. `docs/benchmarks.md`
//! has the numbers.

/// Where the fits stop being true.
const MOST: f64 = 0.5;

/// What similar means for the vectors of a search.
#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub(super) average: f64,
    pub(super) threshold: f64,
}

/// `scale` is `None` in a search without vectors, or when the store has no threshold for them.
pub(super) fn confidence(evidence: f64, similarity: Option<f64>, scale: Option<Scale>) -> f64 {
    let scale = scale.filter(|scale| scale.threshold > scale.average);
    let x = match scale {
        None => -5.0 + 5.2 * evidence,
        Some(Scale { average, threshold }) => {
            let above = similarity.map_or(0.0, |similarity| similarity - average);
            -5.3 + 4.2 * evidence + 1.45 * (above / (threshold - average)).max(0.0)
        }
    };
    (1.0 / (1.0 + (-x).exp())).min(MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_grows_with_what_is_found_and_never_promises_too_much() {
        let scale = Some(Scale {
            average: 0.4,
            threshold: 0.7,
        });
        let nothing = confidence(0.0, None, None);
        assert!(nothing > 0.0 && nothing < 0.01);
        assert!(confidence(0.5, None, None) > confidence(0.2, None, None));
        assert!(confidence(0.0, Some(0.8), scale) > confidence(0.0, Some(0.5), scale));
        assert_eq!(confidence(1.0, Some(1.0), scale), MOST);
        // Less similar than the average counts like the average, and a useless threshold is left out.
        assert_eq!(
            confidence(0.3, Some(0.1), scale),
            confidence(0.3, None, scale)
        );
        let useless = Some(Scale {
            average: 0.4,
            threshold: 0.3,
        });
        assert_eq!(
            confidence(0.3, Some(0.9), useless),
            confidence(0.3, None, None)
        );
    }
}
