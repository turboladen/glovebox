//! The workflow guides the `guide` tool serves: one markdown text per kind of
//! work, compiled into the binary from `glovebox-mcp/guides/`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A kind of work that has a workflow guide. Each value is written as its
/// snake case name, such as `filing_an_invoice`.
// A variant carries no doc comment, because one turns the `enum` list of the
// argument's schema into `oneOf`. `vocab::vocabulary!` is private to
// `glovebox-shared` and derives a column type, which no guide topic needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GuideTopic {
    FilingAnInvoice,
    CapturingAnAdvisory,
    PlanningAJob,
    WhatsComing,
    BuildingTheSchedule,
    FixingMistakes,
    LookingThingsUp,
    Shops,
}

impl GuideTopic {
    /// Every topic, in the order the `guide` tool lists them.
    pub const ALL: [Self; 8] = [
        Self::FilingAnInvoice,
        Self::CapturingAnAdvisory,
        Self::PlanningAJob,
        Self::WhatsComing,
        Self::BuildingTheSchedule,
        Self::FixingMistakes,
        Self::LookingThingsUp,
        Self::Shops,
    ];

    /// The topic's guide as markdown, which opens with a `# ` heading.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::FilingAnInvoice => include_str!("../guides/filing_an_invoice.md"),
            Self::CapturingAnAdvisory => include_str!("../guides/capturing_an_advisory.md"),
            Self::PlanningAJob => include_str!("../guides/planning_a_job.md"),
            Self::WhatsComing => include_str!("../guides/whats_coming.md"),
            Self::BuildingTheSchedule => include_str!("../guides/building_the_schedule.md"),
            Self::FixingMistakes => include_str!("../guides/fixing_mistakes.md"),
            Self::LookingThingsUp => include_str!("../guides/looking_things_up.md"),
            Self::Shops => include_str!("../guides/shops.md"),
        }
    }
}
