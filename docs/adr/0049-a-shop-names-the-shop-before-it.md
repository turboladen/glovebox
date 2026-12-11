# ADR-0049: A shop names the shop before it

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

Two shops in the directory are one dealership at one address under two successive owners. The
owner keeps them apart, and both shops' notes say so, yet a session suggested merging them
because the names and the address matched. The `shops` guide already tells the client to read
both shops' notes before suggesting a merge, but a note is text: nothing in the reads shows the
relationship, and `merge_shops` accepts the pair.

## Decision

**A shop stores the shop that ran the same premises before it.** `shops.predecessor_shop_id` is
nullable, a foreign key to `shops.id` with `ON DELETE SET NULL`, with a CHECK that a shop is not
its own predecessor and an index. A shop has at most one predecessor. The link carries no kind
and no dates.

**One function owns each rule in `services::shop`.**

- `create` and `update` take the predecessor (`update` takes `Option<Option<i32>>`: absent leaves
  it, `null` clears it). An id that names no shop is `NotFound`, in the form the service uses for
  any missing shop. A link that would make a shop come before itself through any chain of
  predecessors is `Invalid` on `predecessor_shop_id`. `check_predecessor` walks the chain inside
  the write's `begin_write` transaction, so two writes at once cannot each close half a loop.
- Two shops may name the same predecessor. A dealership can split into two businesses, and
  nothing in the records needs a shop to have one successor. The reads list every successor.
- `merge` refuses a merge when any two of its shops, the kept one and every merged one, are
  joined through the predecessor chain, in either direction and at any distance. The message says
  they are recorded as successive owners of the same premises and names the two shops. The caller
  passes `SuccessiveOwners::Merge` (the tool's `merge_successive_owners`) after the owner says the
  shops are one business.
- Every merge, insisted on or not, is one ordered sequence, and no insisted merge is refused for
  a loop. (a) Every shop outside the merge that named a merged shop names the kept shop. (b) The
  kept shop's predecessor is the first of its own and then each merged shop's, in `merge_ids`
  order, that lies outside the merge and does not put the kept shop before itself once (a)
  holds. (c) Every candidate not taken, the kept shop's own included, is listed in `discarded`
  with the field `predecessor` and the predecessor's name. The result holds no loop and no
  self-link, and the answer does not depend on which shop is kept: in `A <- B <- C`, merging the
  two ends keeps either one with no predecessor and makes B name the kept shop, and `discarded`
  names B as the predecessor the kept shop could not take. Where the kept shop had a predecessor
  that the merge would turn into a loop, it loses it and the reply says so.
- `delete` leaves its refusal as it is: it concerns services and appointments. A shop that is
  only another shop's predecessor can be deleted, and the key clears that shop's link.

**Every read that returns a shop carries its links in the flat shop keys.** `list_shops` and
`get_shop` return `predecessor_shop_id` and `predecessor_shop_name` (both null when there is no
predecessor) and `successors`, a list of `{shop_id, shop_name}` in name order. The `successors`
key is left out when there are none, as `interval_changes` is.

```json
{"id": 2, "name": "Volkswagen of Clovis", "predecessor_shop_id": 1,
 "predecessor_shop_name": "Clovis Volkswagen"}
{"id": 1, "name": "Clovis Volkswagen", "predecessor_shop_id": null,
 "predecessor_shop_name": null, "successors": [{"shop_id": 2, "shop_name": "Volkswagen of Clovis"}]}
```

One function (`links_among`) judges the links for a list and for a single shop's history, so the
two reads agree. The replies of `add_shop` and `update_shop` return the stored row, which carries
`predecessor_shop_id`.

**The tools say what the link means.** `add_shop` and `update_shop` take `predecessor_shop_id`;
`merge_shops` takes `merge_successive_owners`. The `shops` guide tells the client to ask, when
two names share an address, whether one came before the other, to record that with
`update_shop`, and never to send `merge_successive_owners` before the owner says the two are one
business.

**The shop's page shows the link.** Its head prints "Before it" with the predecessor's linked
name and "After it" with each successor's linked name, and a shop with neither prints neither.
The shops list shows nothing new, and the pages stay read-only.

## Alternatives considered

- **Notes only.** The owner writes the relationship into both shops' notes and the guide tells
  the client to read them. A client that skips the notes,
  or reads a summary that leaves them out, suggests the merge, and the merge tool cannot tell.
- **A typed kind of link (renamed, moved, bought) and dates on the link.** The owner's question is
  only whether two shops are one business, and a kind or a date would be fields nobody reads. A
  later decision can add them to the column's row.
- **Forbidding a shared predecessor.** A split dealership is rare, but refusing it would make the
  directory unable to say what is true, and no rule of the records depends on it.
- **A separate link table.** A shop has at most one predecessor, so a column states that and a
  table would need a uniqueness rule to say the same.

## Consequences

- A merge of two successive owners needs the owner's word twice: once to record the link, and once
  more to merge anyway.
- A deleted shop's successors lose their link, since the key clears it, and the owner can record
  the link again with `update_shop`.
- An older build reads the new column as absent and cannot write it, so every program is rebuilt
  together (the usual upgrade order applies).
- The Garage page, the shops list and the search hits are unchanged.
