//! Round envelope roller — generates legal per-round plans from a 12-slot budget table.
//! Two seeds should produce different but winnable 12-round runs.

use bevy::prelude::*;
use bevy::platform::collections::HashSet;

use crate::agent::AgentKind;
use crate::game::{GameState, Round, StartRound, MAX_ROUNDS};

pub struct RollerPlugin;

/// Run-wide RNG seed. Fresh each time you press Space from the menu.
#[derive(Resource, Clone, Copy)]
pub struct RunSeed(pub u64);

impl Default for RunSeed {
    fn default() -> Self {
        Self(0xC0FFEE)
    }
}

/// Tunable knobs for the roller / friction (tweak freely).
#[derive(Resource)]
pub struct RollerTuning {
    pub moving_pen_speed: f32,
    pub shrink_rate: f32,
    pub shrink_floor_frac: f32,
    pub pillar_radius: f32,
    pub pillar_push: f32,
    pub drain_radius: f32,
    pub drain_rate: f32,
    pub mega_swarm_pop_mult: f32,
    pub dwell_time: f32,
}

impl Default for RollerTuning {
    fn default() -> Self {
        Self {
            moving_pen_speed: 40.0,
            shrink_rate: 0.04,
            shrink_floor_frac: 0.55,
            pillar_radius: 45.0,
            pillar_push: 800.0,
            drain_radius: 70.0,
            drain_rate: 2.5,
            mega_swarm_pop_mult: 1.6,
            dwell_time: 0.55,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SlotBudget {
    pub max_pens: usize,
    pub type_cap: usize, // max non-Basic colors
    pub friction_cap: usize,
    pub allow_disruptor: bool, // gated dwell allowed
    pub allow_sort: bool,      // type-gated dwell demanded
    pub intensity: f32,        // 0..1 scales pop/goals
}

/// Fixed 12-slot complexity table (roles). Contents are rolled within these caps.
pub const SLOT_TABLE: [SlotBudget; 12] = [
    SlotBudget { max_pens: 2, type_cap: 0, friction_cap: 0, allow_disruptor: false, allow_sort: false, intensity: 0.15 },
    SlotBudget { max_pens: 2, type_cap: 1, friction_cap: 0, allow_disruptor: false, allow_sort: false, intensity: 0.20 },
    SlotBudget { max_pens: 2, type_cap: 1, friction_cap: 1, allow_disruptor: true, allow_sort: true, intensity: 0.30 },
    SlotBudget { max_pens: 2, type_cap: 2, friction_cap: 1, allow_disruptor: true, allow_sort: true, intensity: 0.40 },
    SlotBudget { max_pens: 3, type_cap: 2, friction_cap: 1, allow_disruptor: true, allow_sort: true, intensity: 0.50 },
    SlotBudget { max_pens: 3, type_cap: 2, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.55 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.65 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.70 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.80 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.85 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 0.95 },
    SlotBudget { max_pens: 3, type_cap: 3, friction_cap: 2, allow_disruptor: true, allow_sort: true, intensity: 1.00 },
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Interaction {
    ThresholdAny,
    DwellOpen,
    DwellSkittish,
    DwellAnchor,
    DwellFlock,
    DwellContagious,
    MovingPen,
    ShrinkingPen,
    Pillar,
    Drain,
    MegaSwarm,
    FlockBoss,
    ShootingGallery,
}

#[derive(Resource, Default)]
pub struct SeenInteractions(pub HashSet<Interaction>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArcRelease {
    MegaSwarm,
    FlockBoss,
    ShootingGallery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallSide {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct RolledDoor {
    pub side: WallSide,
    pub along: f32,
    pub half_width: f32,
    pub kind: AgentKind,
}

#[derive(Clone, Debug)]
pub enum RolledPen {
    Threshold {
        half_size: f32,
        slot: usize,
        moving: bool,
        shrinking: bool,
    },
    Dwell {
        radius: f32,
        time_required: f32,
        accepts: Option<AgentKind>,
        slot: usize,
        moving: bool,
        shrinking: bool,
    },
}

#[derive(Clone, Debug)]
pub enum FrictionKind {
    Pillar { slot: usize },
    Drain { slot: usize },
}

#[derive(Clone, Debug, Resource)]
pub struct RoundPlan {
    pub round: u32,
    pub pens: Vec<RolledPen>,
    pub doors: Vec<RolledDoor>,
    pub frictions: Vec<FrictionKind>,
    pub arc: Option<ArcRelease>,
    pub types: Vec<AgentKind>,
    pub intensity: f32,
    pub pop_mult: f32,
}

impl Default for RoundPlan {
    fn default() -> Self {
        Self {
            round: 1,
            pens: Vec::new(),
            doors: Vec::new(),
            frictions: Vec::new(),
            arc: None,
            types: vec![AgentKind::Basic],
            intensity: 0.15,
            pop_mult: 1.0,
        }
    }
}

/// Tiny deterministic RNG so two RunSeeds diverge without depending on rand API churn.
struct XorShift64(u64);

impl XorShift64 {
    fn from_seed(seed: u64, round: u32) -> Self {
        Self(seed ^ (round as u64).wrapping_mul(0x9E3779B97F4A7C15))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn gen_range_usize(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u64() as usize % (hi - lo))
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.gen_range_usize(0, items.len())]
    }

    fn chance(&mut self, p: f32) -> bool {
        self.next_f32() < p
    }
}

const NON_BASIC: [AgentKind; 4] = [
    AgentKind::Skittish,
    AgentKind::Anchor,
    AgentKind::Flock,
    AgentKind::Contagious,
];

const ARC_A: [u32; 3] = [4, 5, 6];
const ARC_B: [u32; 2] = [9, 10];

impl Plugin for RollerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RunSeed>();
        app.init_resource::<RollerTuning>();
        app.init_resource::<SeenInteractions>();
        app.init_resource::<RoundPlan>();

        app.add_systems(OnEnter(GameState::Playing), roll_on_enter_playing);
    }
}

fn roll_on_enter_playing(
    mut start: MessageWriter<StartRound>,
    mut plan: ResMut<RoundPlan>,
    seed: Res<RunSeed>,
    mut seen: ResMut<SeenInteractions>,
    round: Res<Round>,
    tuning: Res<RollerTuning>,
) {
    seen.0.clear();
    *plan = roll_round(round.current, seed.0, &mut seen, &tuning);
    info!("Rolled round {} (seed {})", round.current, seed.0);
    start.write(StartRound {
        round: round.current,
    });
}

pub fn roll_next_round(
    round: u32,
    seed: u64,
    seen: &mut SeenInteractions,
    tuning: &RollerTuning,
) -> RoundPlan {
    roll_round(round, seed, seen, tuning)
}

fn roll_round(
    round: u32,
    seed: u64,
    seen: &mut SeenInteractions,
    tuning: &RollerTuning,
) -> RoundPlan {
    let idx = (round.saturating_sub(1) as usize).min(MAX_ROUNDS as usize - 1);
    let budget = SLOT_TABLE[idx];
    let mut rng = XorShift64::from_seed(seed, round);

    // --- types (≤ type_cap non-Basic, always include Basic) ---
    let mut types = vec![AgentKind::Basic];
    let mut pool: Vec<AgentKind> = NON_BASIC.to_vec();
    // Prefer unseen gated interactions when sorting.
    shuffle(&mut pool, &mut rng);
    for &k in &pool {
        if types.len() - 1 >= budget.type_cap {
            break;
        }
        if rng.chance(0.55 + budget.intensity * 0.35) {
            types.push(k);
        }
    }
    // Hard cap: ≤3 non-Basic
    while types.len() > 4 {
        types.pop();
    }

    // --- arc release ---
    let arc = pick_arc(round, &mut rng, seen);
    let mut pop_mult = 1.0;
    if let Some(ArcRelease::MegaSwarm) = arc {
        pop_mult = tuning.mega_swarm_pop_mult;
        seen.0.insert(Interaction::MegaSwarm);
    }
    if let Some(ArcRelease::FlockBoss) = arc {
        if !types.contains(&AgentKind::Flock) {
            if types.len() < 4 {
                types.push(AgentKind::Flock);
            } else {
                types[1] = AgentKind::Flock;
            }
        }
        seen.0.insert(Interaction::FlockBoss);
        pop_mult = pop_mult.max(1.25);
    }
    if let Some(ArcRelease::ShootingGallery) = arc {
        seen.0.insert(Interaction::ShootingGallery);
    }

    // --- pens ---
    let pen_count = if matches!(arc, Some(ArcRelease::ShootingGallery)) {
        budget.max_pens
    } else {
        rng.gen_range_usize(1, budget.max_pens + 1).max(1)
    };

    let mut pens = Vec::new();
    let mut used_gate = false;
    let gated_kinds: Vec<AgentKind> = types.iter().copied().filter(|k| *k != AgentKind::Basic).collect();

    for slot in 0..pen_count {
        let want_dwell = if slot == 0 && matches!(arc, Some(ArcRelease::ShootingGallery)) {
            false // gallery: prefer thresholds
        } else {
            rng.chance(0.45 + budget.intensity * 0.2)
        };

        let moving = budget.friction_cap > 0 && rng.chance(0.25 + budget.intensity * 0.15);
        let shrinking = budget.friction_cap > 0 && rng.chance(0.2 + budget.intensity * 0.1);

        if want_dwell {
            let accepts = if budget.allow_sort && !gated_kinds.is_empty() && (budget.allow_disruptor || rng.chance(0.7))
            {
                // Prefer an unseen gate interaction.
                let preferred = gated_kinds.iter().copied().find(|k| {
                    !seen.0.contains(&gate_interaction(*k))
                });
                let kind = preferred.unwrap_or_else(|| *rng.pick(&gated_kinds));
                used_gate = true;
                seen.0.insert(gate_interaction(kind));
                Some(kind)
            } else if budget.allow_disruptor && !gated_kinds.is_empty() && rng.chance(0.35) {
                let kind = *rng.pick(&gated_kinds);
                used_gate = true;
                seen.0.insert(gate_interaction(kind));
                Some(kind)
            } else {
                seen.0.insert(Interaction::DwellOpen);
                None
            };

            // Constraint: type-gating dwell-only (already enforced by structure).
            pens.push(RolledPen::Dwell {
                radius: 95.0 - budget.intensity * 10.0,
                time_required: tuning.dwell_time,
                accepts,
                slot,
                moving,
                shrinking,
            });
        } else {
            seen.0.insert(Interaction::ThresholdAny);
            pens.push(RolledPen::Threshold {
                half_size: 88.0 - budget.intensity * 8.0,
                slot,
                moving,
                shrinking,
            });
        }

        if moving {
            seen.0.insert(Interaction::MovingPen);
        }
        if shrinking {
            seen.0.insert(Interaction::ShrinkingPen);
        }
    }

    // Ensure ≥1 unseen interaction when possible: if nothing new, force a dwell gate or friction.
    ensure_unseen_interaction(
        &mut pens,
        &mut rng,
        seen,
        &budget,
        &gated_kinds,
        used_gate,
        tuning,
    );

    // --- frictions (pillars / drain) — no drain + multi-pen ---
    let mut frictions = Vec::new();
    let multi_pen = pens.len() > 1;
    let friction_slots = budget.friction_cap.min(2);
    for i in 0..friction_slots {
        if !rng.chance(0.4 + budget.intensity * 0.3) {
            continue;
        }
        if !multi_pen && rng.chance(0.35) {
            frictions.push(FrictionKind::Drain { slot: i });
            seen.0.insert(Interaction::Drain);
        } else {
            frictions.push(FrictionKind::Pillar { slot: i + 3 });
            seen.0.insert(Interaction::Pillar);
        }
    }

    // --- doors from types in play ---
    let doors = roll_doors(&types, arc, &mut rng);

    RoundPlan {
        round,
        pens,
        doors,
        frictions,
        arc,
        types,
        intensity: budget.intensity,
        pop_mult,
    }
}

fn gate_interaction(kind: AgentKind) -> Interaction {
    match kind {
        AgentKind::Skittish => Interaction::DwellSkittish,
        AgentKind::Anchor => Interaction::DwellAnchor,
        AgentKind::Flock => Interaction::DwellFlock,
        AgentKind::Contagious => Interaction::DwellContagious,
        AgentKind::Basic => Interaction::DwellOpen,
    }
}

fn pick_arc(round: u32, rng: &mut XorShift64, seen: &mut SeenInteractions) -> Option<ArcRelease> {
    let in_a = ARC_A.contains(&round);
    let in_b = ARC_B.contains(&round);
    if !in_a && !in_b {
        return None;
    }
    // Rotate through release types; prefer unseen.
    let order = [
        ArcRelease::MegaSwarm,
        ArcRelease::FlockBoss,
        ArcRelease::ShootingGallery,
    ];
    let idx = ((round + (rng.next_u64() % 3) as u32) % 3) as usize;
    let mut choice = order[idx];
    for _ in 0..3 {
        let inter = match choice {
            ArcRelease::MegaSwarm => Interaction::MegaSwarm,
            ArcRelease::FlockBoss => Interaction::FlockBoss,
            ArcRelease::ShootingGallery => Interaction::ShootingGallery,
        };
        if !seen.0.contains(&inter) {
            return Some(choice);
        }
        choice = match choice {
            ArcRelease::MegaSwarm => ArcRelease::FlockBoss,
            ArcRelease::FlockBoss => ArcRelease::ShootingGallery,
            ArcRelease::ShootingGallery => ArcRelease::MegaSwarm,
        };
    }
    Some(choice)
}

fn ensure_unseen_interaction(
    pens: &mut Vec<RolledPen>,
    rng: &mut XorShift64,
    seen: &mut SeenInteractions,
    budget: &SlotBudget,
    gated_kinds: &[AgentKind],
    used_gate: bool,
    tuning: &RollerTuning,
) {
    let only_basic = pens.iter().all(|p| match p {
        RolledPen::Threshold {
            moving,
            shrinking,
            ..
        } => !moving && !shrinking,
        RolledPen::Dwell {
            accepts,
            moving,
            shrinking,
            ..
        } => accepts.is_none() && !moving && !shrinking,
    });
    if !only_basic {
        return;
    }
    if budget.allow_sort && !gated_kinds.is_empty() && !used_gate {
        let kind = *rng.pick(gated_kinds);
        if let Some(RolledPen::Dwell { accepts, .. }) =
            pens.iter_mut().find(|p| matches!(p, RolledPen::Dwell { .. }))
        {
            *accepts = Some(kind);
        } else {
            pens.push(RolledPen::Dwell {
                radius: 95.0,
                time_required: tuning.dwell_time,
                accepts: Some(kind),
                slot: pens.len(),
                moving: false,
                shrinking: false,
            });
        }
        seen.0.insert(gate_interaction(kind));
    } else if let Some(p) = pens.first_mut() {
        match p {
            RolledPen::Threshold { moving, .. } => {
                *moving = true;
                seen.0.insert(Interaction::MovingPen);
            }
            RolledPen::Dwell { shrinking, .. } => {
                *shrinking = true;
                seen.0.insert(Interaction::ShrinkingPen);
            }
        }
    }
}

fn roll_doors(
    types: &[AgentKind],
    arc: Option<ArcRelease>,
    rng: &mut XorShift64,
) -> Vec<RolledDoor> {
    let sides = [
        WallSide::Left,
        WallSide::Right,
        WallSide::Top,
        WallSide::Bottom,
    ];
    let mut doors = Vec::new();
    // Always two Basic-capable doors.
    doors.push(RolledDoor {
        side: WallSide::Left,
        along: 0.35,
        half_width: 40.0,
        kind: AgentKind::Basic,
    });
    doors.push(RolledDoor {
        side: WallSide::Right,
        along: 0.65,
        half_width: 40.0,
        kind: if matches!(arc, Some(ArcRelease::FlockBoss)) {
            AgentKind::Flock
        } else {
            AgentKind::Basic
        },
    });

    for (i, &kind) in types.iter().filter(|k| **k != AgentKind::Basic).enumerate() {
        let side = sides[(i + 2) % sides.len()];
        let along = 0.3 + 0.2 * (i as f32);
        doors.push(RolledDoor {
            side,
            along: along.clamp(0.2, 0.8),
            half_width: 35.0,
            kind,
        });
    }

    if matches!(arc, Some(ArcRelease::FlockBoss)) {
        doors.push(RolledDoor {
            side: WallSide::Bottom,
            along: 0.5,
            half_width: 50.0,
            kind: AgentKind::Flock,
        });
    }

    // Light shuffle of along jitter
    for d in &mut doors {
        d.along = (d.along + (rng.next_f32() - 0.5) * 0.1).clamp(0.15, 0.85);
    }
    doors
}

fn shuffle<T>(items: &mut [T], rng: &mut XorShift64) {
    for i in (1..items.len()).rev() {
        let j = rng.gen_range_usize(0, i + 1);
        items.swap(i, j);
    }
}
