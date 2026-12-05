//! The questions of the Language and Deploy points as JSON, for an
//! extension that is a program.
//!
//! urepo writes one [`Asked`] to the program and reads one [`Answered`].
//! Both carry a version. urepo reads an answer of [`VERSION`] or of an older
//! version, so an extension written for one version of urepo keeps working
//! with the next.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{BuildQuestion, RunQuestion};
use crate::language::{FindQuestion, TasksQuestion};

/// The version of the questions and answers that this urepo writes. It reads
/// each version from 1 up to this one.
pub const VERSION: u32 = 1;

/// One question, named by `ask`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Question {
    /// `find`, to a language extension.
    Find(FindQuestion),
    /// `tasks`, to a language extension.
    Tasks(TasksQuestion),
    /// `build`, to a deploy extension.
    Build(BuildQuestion),
    /// `run`, to a deploy extension.
    Run(RunQuestion),
    /// `verify`, to a deploy extension, after `run`.
    Verify(RunQuestion),
}

/// A question with its version, as urepo writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The question, tagged by `ask`.
    #[serde(flatten)]
    pub question: Question,
    /// The version of the question.
    pub version: u32,
}

/// An answer with its version, as an extension writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered<T> {
    /// The version of the answer.
    pub version: u32,
    /// The fields of the answer, beside `version`.
    #[serde(flatten)]
    pub answer: T,
}

/// An answer that urepo cannot read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum QuestionError {
    /// The text is not the JSON of the answer.
    #[error(
        "the answer is not the JSON that urepo expects: {reason}\n  fix: use a version of the extension that answers the questions of this urepo"
    )]
    Malformed {
        /// What the parser reported.
        reason: String,
    },
    /// The answer has a version that this urepo does not read.
    #[error(
        "the answer has version {found}, and this urepo reads versions 1 to {VERSION}\n  fix: use a version of the extension that answers version {VERSION}"
    )]
    Version {
        /// The version of the answer.
        found: u32,
    },
}

impl Asked {
    /// `question` at [`VERSION`].
    #[must_use]
    pub const fn new(question: Question) -> Self {
        Self {
            question,
            version: VERSION,
        }
    }
}

impl<T: DeserializeOwned> Answered<T> {
    /// `answer` at [`VERSION`].
    #[must_use]
    pub const fn new(answer: T) -> Self {
        Self {
            version: VERSION,
            answer,
        }
    }

    /// Reads the answer in `text`.
    ///
    /// # Errors
    ///
    /// [`QuestionError::Malformed`] when `text` is not the JSON of an answer,
    /// and [`QuestionError::Version`] when its version is 0 or newer than
    /// [`VERSION`].
    pub fn read(text: &str) -> Result<T, QuestionError> {
        let malformed = |error: serde_json::Error| QuestionError::Malformed {
            reason: error.to_string(),
        };
        let value: serde_json::Value = serde_json::from_str(text).map_err(malformed)?;
        let found = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .and_then(|version| u32::try_from(version).ok());
        match found {
            Some(1..=VERSION) => {}
            Some(found) => return Err(QuestionError::Version { found }),
            None => {
                return Err(QuestionError::Malformed {
                    reason: "it has no version".to_owned(),
                });
            }
        }
        let answered: Self = serde_json::from_value(value).map_err(malformed)?;
        Ok(answered.answer)
    }
}
