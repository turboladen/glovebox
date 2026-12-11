//! How much of a record a tool's reply holds.

crate::vocab::vocabulary! {
    /// How much of a record a reply shows.
    pub enum Detail {
        Short => "short",
        Full => "full",
    }
}

impl Default for Detail {
    /// The short form, which a reply holds unless the whole record is asked
    /// for.
    fn default() -> Self {
        Self::Short
    }
}
