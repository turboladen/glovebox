# ADR-0051: A car has a printable disclosures page

- **Status:** Accepted
- **Where it shows:** `/vehicles/{vid}/disclosures/print`, linked from the car's History tab beside the printable history.
- **Date:** 2026-12-11

## Context

A car being sold needs two records. The printable service history (ADR-0025) states what was done
to the car, and it leaves out incidents and recalls on purpose, because it is written for a buyer
to check the work. A seller also owes a buyer what is wrong or was wrong: accidents, problems that
are still open and recalls that were never done. The records hold all of it, but no page states it
in one place, and an incident row carries much more than a buyer should see, such as the notes
the owner wrote to themselves and the other driver's and the insurer's details.

## Decision

**A second printable page lists three things**: every accident, every open incident and every open
recall. It is a separate page and the printable history does not change.

**Accidents** are every incident of the category `accident`, unresolved and resolved. A resolved
accident is a disclosure, because a buyer may want to know a repaired car was hit. When a service
resolved it, the item names that service's date and shop in one line, and an accident the owner
marked resolved by hand names no service, even when a service resolved it earlier.

**Open incidents** are every unresolved incident whose category is neither `note` nor `accident`.
An open accident is in the first list only, so nothing prints twice. A resolved incident that is
not an accident is not listed, and neither are notes.

**Open recalls** are the recalls that read `open` or `planned`. A planned recall is still not
done. A recall found under a broader model line prints `recall::line_note`, as the Open work page
does.

**Planned work is not listed.** A job on the list says what the owner intends, not what a buyer
should know.

**Each list is oldest first**, by the order the incident lists use, which counts a month or a year
as the end of its span. An incident with an unknown date comes after every dated one, as it does
in the project's other lists.

**An item prints its date, its title and its description.** A date is a day, a month, a year or
"Date unknown". A section with nothing in it prints a sentence that says so (`No accident is on
record.`, `No open incident is on record.`, `No open recall is on record.`), because on a
disclosure sheet an empty section is a statement.

**What never prints.** The incident table holds these columns, and the page prints only the date
(`occurred_at`), `title` and `description`, with whether the incident is resolved:

- Never read by the page: `obd_codes`, `notes`, `fault`, `other_party_name`, `other_party_phone`,
  `other_party_email`, `other_party_insurance`, `other_party_policy_number`,
  `insurance_claim_number`, `insurance_adjuster`, `insurance_adjuster_phone`,
  `total_repair_cost_cents` and its currency, `deductible_cents` and its currency,
  `insurance_payout_cents` and its currency, `odometer`, `recurrence_of_id`, the followups and the
  bookkeeping stamps.

`disclosures::for_vehicle` builds its own small types (`DisclosedIncident`, `DisclosedRecall`)
from the incident rows. They do not carry the incident model, so a template cannot print a
private field, and a new column on `incidents` stays private until someone adds it to the type on
purpose. A test creates an incident whose private fields hold marker words and an accident with a
claim number and costs, and asserts that the page prints none of them.

**The page is plain, as the printable history is** (ADR-0009, ADR-0025). It reuses the `ws`
classes and print rules, its head names the car, the VIN, the day it was printed and one sentence
saying the page lists what the owner's records hold on that day, and links on it print as plain
text.

## Alternatives

- **A section inside the printable history.** That page is a service book and a buyer reads it
  to check work. Disclosures change the reader's question, and an owner may want to hand over one
  without the other.
- **Print the incident model and hide fields in the template.** A template that must remember
  which fields to leave out loses a private field the first time someone adds a column.
- **List planned work.** It describes intent and costs, and a buyer is owed neither.
- **List every incident.** Minor resolved noises are not a disclosure, and a long list buries the
  accidents.

## Consequences

- One more page, one template and one shared read.
- A seller who does not want an incident disclosed has to change its category or resolve it, and
  an accident cannot be hidden.
- The owner's wording in a title or description prints as written, so it must not hold anything
  private.
- An unknown-dated accident prints last in its list, below the dated ones.
