// Sites and floor-plan checks.

/** GET /api/sites: a built-in floor that can be switched to. */
export interface SiteInfo {
  id: string
  name: string
  width_m: number
  depth_m: number
  tills: number // staffed checkouts available (a custom plan needs at least one)
  self_checkouts: number
  active: boolean
  /** Made in the floor-plan editor (can be edited and deleted); built-in sites are templates. */
  custom: boolean
}

/** POST /api/spaces/check and the `check` field of a refused save. Messages are plain owner words. */
export interface SpaceCheck {
  ok: boolean // no errors: the simulator can run this floor plan
  errors: string[] // must fix, e.g. "Add a walkway: mark where people walk past the checkouts."
  warnings: string[] // may run but looks odd, e.g. "Checkout 3 is 0.2 m from a shelf."
  checkouts: number // staffed
  self_checkouts: number
  lines: number // queue lines the simulator will form
}
