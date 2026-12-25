//! How a model is used, as the dataclasses of `memoryd_models._types`.

use memoryd_models::{Model, Pooling, Recipe};
use pyo3::exceptions::{PyNotImplementedError, PyTypeError, PyValueError};
use pyo3::prelude::*;

const FIRST: &str = "first";
const MEAN: &str = "mean";

/// A recipe of the caller.
pub struct Given(pub Recipe);

impl<'py> FromPyObject<'_, 'py> for Given {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        let class = value
            .py()
            .import("memoryd_models._types")?
            .getattr("Recipe")?;
        if !value.is_instance(&class)? {
            let name = value.get_type().name()?;
            return Err(PyTypeError::new_err(format!("expected Recipe, got {name}")));
        }
        let pooling = match value.getattr("pooling")?.extract::<String>()?.as_str() {
            FIRST => Pooling::First,
            MEAN => Pooling::Mean,
            other => {
                let message = format!("the pooling {other:?} is neither \"first\" nor \"mean\"");
                return Err(PyValueError::new_err(message));
            }
        };
        let text = |name| value.getattr(name)?.extract::<String>();
        let mut recipe = Recipe::new(text("id")?, pooling)
            .prefixes(text("before_question")?, text("before_passage")?);
        recipe.min_similarity = value.getattr("min_similarity")?.extract()?;
        Ok(Self(recipe))
    }
}

/// The known models in a fixed order.
#[pyfunction]
pub fn models(py: Python<'_>) -> PyResult<Vec<Bound<'_, PyAny>>> {
    let types = py.import("memoryd_models._types")?;
    let describe = |model: Model| {
        let recipe = model.recipe().map(|recipe| to_python(&types, &recipe));
        types.getattr("ModelInfo")?.call1((
            model.name(),
            model.origin(),
            model.bytes(),
            recipe.transpose()?,
        ))
    };
    Model::ALL.into_iter().map(describe).collect()
}

fn to_python<'py>(types: &Bound<'py, PyModule>, recipe: &Recipe) -> PyResult<Bound<'py, PyAny>> {
    let pooling = match recipe.pooling {
        Pooling::First => FIRST,
        Pooling::Mean => MEAN,
        // The enumeration can grow, but the crate is built together with this package.
        _ => {
            return Err(PyNotImplementedError::new_err(
                "the crate has a pooling this package was not adapted to",
            ));
        }
    };
    types.getattr("Recipe")?.call1((
        &*recipe.id,
        pooling,
        &*recipe.before_question,
        &*recipe.before_passage,
        recipe.min_similarity,
    ))
}
