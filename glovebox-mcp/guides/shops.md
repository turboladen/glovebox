# The shop directory

Each shop is one record, so its history stays together. `list_shops` lists them with how many
services and appointments name each, and `get_shop` reads one shop's history across every car:
its services with what each cost Steve, and its appointments. Answer "who did this" or "what has
this shop cost me" from it.

- Before adding a shop with `add_shop`, check `list_shops`. When a new name looks like a listed
  shop (a dealer under its other name, the same shop with or without its address), ask Steve
  whether it is the same shop. A second shop of the same name is refused unless both carry
  different addresses, as two locations of one chain do.
- Before suggesting a merge, read both shops' notes. Two names at one address can be two
  successive owners, which Steve keeps apart. When two names share an address, ask whether one
  came before the other, and record the answer with `update_shop`: set the newer shop's
  `predecessor_shop_id` to the older one (`add_shop` takes it too). Both shops' reads then show
  `predecessor_shop_id`, `predecessor_shop_name` and `successors`. Never merge shops the links
  join, directly or through other shops, without Steve's word: `merge_shops` refuses them, and
  `merge_successive_owners` is sent as `true` only after he says the shops are one business. Tell
  him about each predecessor in the `discarded` list of that merge.
- When two listed shops are one, ask Steve which name to keep and fold them together with
  `merge_shops`. Tell him about every value in its `discarded` list. Every service and appointment
  of the merged shop then reads the kept shop's name, and `search_records` finds the shop and its
  newest services by the shop's name or address. With `vehicle_id`, it finds a shop only when a
  service or an appointment of that car names it.
- `update_shop` corrects a shop's details. `delete_shop` removes only a shop nothing names; merge
  a shop with history instead.
