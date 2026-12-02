//! A GitHub account, as far as release condition checks distinguish accounts.

/// An account and what kind it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// Its login, such as `felipe` or `urepo[bot]`.
    pub login: String,
    /// Its kind.
    pub kind: AccountKind,
}

/// The kinds of account that GitHub reports as `type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    /// A person.
    User,
    /// An app or a bot, which acts without a person.
    Bot,
    /// An organization, which cannot review.
    Organization,
}
