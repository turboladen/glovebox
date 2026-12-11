/// A shop to add to the directory.
#[derive(Debug, Clone, Default)]
pub struct NewShop {
    pub name: String,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub specialty: Option<String>,
    pub notes: Option<String>,
    /// The shop that ran the same premises before this one.
    pub predecessor_shop_id: Option<i32>,
}

/// Changes to a shop. An absent field is left alone and `Some(None)` clears
/// it; the name cannot be cleared.
#[derive(Debug, Clone, Default)]
pub struct UpdateShop {
    pub name: Option<String>,
    pub address: Option<Option<String>>,
    pub phone: Option<Option<String>>,
    pub website: Option<Option<String>>,
    pub specialty: Option<Option<String>>,
    pub notes: Option<Option<String>>,
    /// The shop before this one; `Some(None)` clears the link.
    pub predecessor_shop_id: Option<Option<i32>>,
}

/// The shop a service or appointment names: a directory entry by id, or by a
/// name that must match exactly one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShopChoice {
    Id(i32),
    Name(String),
}

impl ShopChoice {
    /// True for a name with nothing but whitespace, which names no shop.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        matches!(self, ShopChoice::Name(name) if name.trim().is_empty())
    }

    /// The argument a refusal about this choice names.
    #[must_use]
    pub fn field(&self) -> &'static str {
        match self {
            ShopChoice::Id(_) => "shop_id",
            ShopChoice::Name(_) => "shop_name",
        }
    }
}
