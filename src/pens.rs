use bevy::prelude::*;
use bevy::platform::collections::HashMap;
use rand::RngExt;

use crate::{
    AppSet,
    agent::{Agent, AgentAssets, AgentKind, Flee, PreSteerVelocity, Velocity},
    game::{
        AgentsBanked, GameState, RoundCleared, RoundDifficulty, StartRound, WorldBounds,
        difficulty_for_round,
    },
};

pub struct PenPlugin;

#[derive(Component)]
struct Pen {
    progress: f32,
    goal: f32,
    locked: bool,
    bound_radius: f32,
}

/// Square pen — batch-banks everyone inside when count hits goal.
#[derive(Component)]
struct ThresholdPen {
    half_size: f32,
}

/// Circle pen — banks agents individually after dwell time.
#[derive(Component)]
struct DwellPen {
    radius: f32,
    time_required: f32,
    banked: u32,
}

#[derive(Component)]
struct AcceptsOnly(AgentKind);

#[derive(Component)]
struct Banking {
    time_in_pen: f32,
    pen: Entity,
}

#[derive(Component)]
pub struct Banked {
    pen: Entity,
    orbit_radius: f32,
}

/// Per-round pen recipe — spawned from data, not hardcoded pairs.
#[derive(Clone, Copy)]
enum PenSpec {
    Threshold {
        half_size: f32,
        slot: usize,
    },
    Dwell {
        radius: f32,
        time_required: f32,
        accepts: Option<AgentKind>,
        slot: usize,
    },
}

fn layout_for_round(round: u32) -> Vec<PenSpec> {
    match round {
        1..=2 => vec![
            PenSpec::Threshold {
                half_size: 90.0,
                slot: 0,
            },
            PenSpec::Dwell {
                radius: 100.0,
                time_required: 0.6,
                accepts: None,
                slot: 1,
            },
        ],
        3..=4 => vec![
            PenSpec::Threshold {
                half_size: 90.0,
                slot: 0,
            },
            PenSpec::Dwell {
                radius: 100.0,
                time_required: 0.6,
                accepts: Some(AgentKind::Skittish),
                slot: 1,
            },
        ],
        5..=7 => vec![
            PenSpec::Threshold {
                half_size: 85.0,
                slot: 0,
            },
            PenSpec::Dwell {
                radius: 95.0,
                time_required: 0.55,
                accepts: Some(AgentKind::Flock),
                slot: 1,
            },
            PenSpec::Dwell {
                radius: 95.0,
                time_required: 0.55,
                accepts: Some(AgentKind::Skittish),
                slot: 2,
            },
        ],
        8..=9 => vec![
            PenSpec::Threshold {
                half_size: 80.0,
                slot: 0,
            },
            PenSpec::Dwell {
                radius: 90.0,
                time_required: 0.5,
                accepts: Some(AgentKind::Contagious),
                slot: 1,
            },
            PenSpec::Dwell {
                radius: 90.0,
                time_required: 0.5,
                accepts: Some(AgentKind::Flock),
                slot: 2,
            },
        ],
        _ => vec![
            PenSpec::Threshold {
                half_size: 80.0,
                slot: 0,
            },
            PenSpec::Threshold {
                half_size: 80.0,
                slot: 1,
            },
            PenSpec::Dwell {
                radius: 90.0,
                time_required: 0.5,
                accepts: Some(AgentKind::Contagious),
                slot: 2,
            },
        ],
    }
}

impl Plugin for PenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, setup_round_pens);
        app.add_systems(OnExit(GameState::Playing), cleanup_pens);
        app.add_systems(
            Update,
            (
                draw_pens,
                threshold_bank,
                update_banking_timers,
                dwell_bank,
                orbit_banked,
                detect_round_cleared,
            )
                .in_set(AppSet::Pens),
        );
    }
}

fn bank_agent(
    commands: &mut Commands,
    agent: Entity,
    pen: Entity,
    orbit_radius: f32,
    assets: &AgentAssets,
) {
    commands
        .entity(agent)
        .remove::<(Flee, PreSteerVelocity, Banking)>();
    commands.entity(agent).insert((
        Banked { pen, orbit_radius },
        MeshMaterial2d(assets.banked.clone()),
    ));
}

fn setup_round_pens(
    mut commands: Commands,
    mut start_events: MessageReader<StartRound>,
    bounds: Res<WorldBounds>,
    pens: Query<Entity, With<Pen>>,
) {
    for event in start_events.read() {
        for entity in &pens {
            commands.entity(entity).despawn();
        }

        let diff = difficulty_for_round(event.round);
        let layout = layout_for_round(event.round);
        let positions = slot_positions(layout.len().max(1), &bounds);

        for spec in layout {
            spawn_pen_from_spec(&mut commands, spec, &positions, &diff);
        }
    }
}

fn spawn_pen_from_spec(
    commands: &mut Commands,
    spec: PenSpec,
    positions: &[Vec2],
    diff: &RoundDifficulty,
) {
    match spec {
        PenSpec::Threshold { half_size, slot } => {
            let pos = positions[slot.min(positions.len() - 1)];
            commands.spawn((
                Pen {
                    progress: 0.0,
                    goal: diff.threshold_goal,
                    locked: false,
                    bound_radius: half_size * 1.15,
                },
                ThresholdPen { half_size },
                Transform::from_translation(pos.extend(0.0)),
            ));
        }
        PenSpec::Dwell {
            radius,
            time_required,
            accepts,
            slot,
        } => {
            let pos = positions[slot.min(positions.len() - 1)];
            let entity = commands
                .spawn((
                    Pen {
                        progress: 0.0,
                        goal: diff.dwell_goal,
                        locked: false,
                        bound_radius: radius,
                    },
                    DwellPen {
                        radius,
                        time_required,
                        banked: 0,
                    },
                    Transform::from_translation(pos.extend(0.0)),
                ))
                .id();
            if let Some(kind) = accepts {
                commands.entity(entity).insert(AcceptsOnly(kind));
            }
        }
    }
}

fn slot_positions(count: usize, bounds: &WorldBounds) -> Vec<Vec2> {
    let margin = 180.0;
    let (min, max) = playable_area(bounds, margin);
    let center = (min + max) * 0.5;
    let half = (max - min) * 0.5;

    if count == 1 {
        return vec![center];
    }

    (0..count)
        .map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / count as f32 - std::f32::consts::FRAC_PI_2;
            let offset = Vec2::new(angle.cos(), angle.sin()) * half * 0.5;
            (center + offset).clamp(min, max)
        })
        .collect()
}

fn playable_area(bounds: &WorldBounds, margin: f32) -> (Vec2, Vec2) {
    let min = bounds.min + Vec2::splat(margin);
    let max = bounds.max - Vec2::splat(margin);
    if max.x > min.x && max.y > min.y {
        (min, max)
    } else {
        (Vec2::new(-500.0, -280.0), Vec2::new(500.0, 280.0))
    }
}

fn inside_square(center: Vec2, half: f32, pos: Vec2) -> bool {
    let d = (pos - center).abs();
    d.x < half && d.y < half
}

fn cleanup_pens(
    mut commands: Commands,
    pens: Query<Entity, With<Pen>>,
    agents: Query<Entity, With<Agent>>,
) {
    for entity in &pens {
        commands.entity(entity).despawn();
    }
    for entity in &agents {
        commands.entity(entity).despawn();
    }
}

fn draw_pens(
    mut gizmos: Gizmos,
    thresholds: Query<(&Transform, &Pen, &ThresholdPen), Without<DwellPen>>,
    dwells: Query<(&Transform, &Pen, &DwellPen, Option<&AcceptsOnly>)>,
) {
    for (transform, pen, threshold) in &thresholds {
        let center = transform.translation.truncate();
        let ring_color = pen_ring_color(pen.locked, None);
        let size = threshold.half_size * 2.0;
        gizmos.rect_2d(Isometry2d::from_translation(center), Vec2::splat(size), ring_color);
        draw_square_progress(&mut gizmos, center, threshold.half_size, pen);
    }

    for (transform, pen, dwell, accepts) in &dwells {
        let center = transform.translation.truncate();
        let filter = accepts.map(|a| a.0);
        let ring_color = pen_ring_color(pen.locked, filter);
        gizmos.circle_2d(center, dwell.radius, ring_color);
        draw_progress_arc(&mut gizmos, center, pen, dwell.radius);
    }
}

fn pen_ring_color(locked: bool, filter: Option<AgentKind>) -> Color {
    if locked {
        return Color::srgb(0.4, 0.9, 0.4);
    }
    filter
        .map(|k| k.stats().color)
        .unwrap_or(Color::srgb(0.9, 0.9, 0.9))
}

fn draw_progress_arc(gizmos: &mut Gizmos, center: Vec2, pen: &Pen, radius: f32) {
    let fraction = (pen.progress / pen.goal).clamp(0.0, 1.0);
    if fraction > 0.0 {
        gizmos
            .arc_2d(
                Isometry2d::from_translation(center),
                fraction * std::f32::consts::TAU,
                radius,
                Color::srgb(0.3, 0.7, 1.0),
            )
            .resolution(64);
    }
}

/// Walk an inset square perimeter clockwise from the top-left corner.
/// Inset so the blue stroke isn't z-fighting the white outline.
fn draw_square_progress(gizmos: &mut Gizmos, center: Vec2, half: f32, pen: &Pen) {
    let fraction = (pen.progress / pen.goal).clamp(0.0, 1.0);
    if fraction <= 0.0 {
        return;
    }

    let color = Color::srgb(0.3, 0.7, 1.0);
    let h = half * 0.92;
    let tl = center + Vec2::new(-h, h);
    let tr = center + Vec2::new(h, h);
    let br = center + Vec2::new(h, -h);
    let bl = center + Vec2::new(-h, -h);
    let corners = [tl, tr, br, bl, tl];

    let perimeter = h * 8.0;
    let mut remaining = perimeter * fraction;

    for i in 0..4 {
        let a = corners[i];
        let b = corners[i + 1];
        let edge_len = (b - a).length();
        if remaining >= edge_len {
            gizmos.line_2d(a, b, color);
            remaining -= edge_len;
        } else if remaining > 0.0 {
            let t = remaining / edge_len;
            gizmos.line_2d(a, a.lerp(b, t), color);
            break;
        }
    }
}

fn threshold_bank(
    mut commands: Commands,
    mut pens: Query<(Entity, &Transform, &mut Pen, &ThresholdPen), Without<DwellPen>>,
    free_agents: Query<(Entity, &Transform, &AgentKind), (With<Agent>, Without<Banked>)>,
    agent_assets: Res<AgentAssets>,
    mut banked_events: MessageWriter<AgentsBanked>,
) {
    let mut rng = rand::rng();

    for (pen_entity, pen_transform, mut pen, threshold) in &mut pens {
        if pen.locked {
            continue;
        }
        let center = pen_transform.translation.truncate();

        let inside: Vec<(Entity, AgentKind)> = free_agents
            .iter()
            .filter(|(_, t, _)| {
                inside_square(center, threshold.half_size, t.translation.truncate())
            })
            .map(|(e, _, kind)| (e, *kind))
            .collect();

        pen.progress = inside.len() as f32;

        if pen.progress < pen.goal {
            continue;
        }

        pen.locked = true;

        let mut by_kind: HashMap<AgentKind, usize> = HashMap::new();
        for (_, kind) in &inside {
            *by_kind.entry(*kind).or_default() += 1;
        }

        for (kind, count) in by_kind {
            banked_events.write(AgentsBanked {
                count,
                pen: pen_entity,
                kind,
            });
        }

        for (agent, _) in inside {
            let orbit_radius = pen.bound_radius * rng.random_range(0.45..0.82);
            bank_agent(
                &mut commands,
                agent,
                pen_entity,
                orbit_radius,
                &agent_assets,
            );
        }
    }
}

fn update_banking_timers(
    mut commands: Commands,
    time: Res<Time>,
    dwell_pens: Query<(Entity, &Transform, &DwellPen, &Pen, Option<&AcceptsOnly>)>,
    mut agents: Query<
        (Entity, &Transform, &AgentKind, Option<&mut Banking>),
        (With<Agent>, Without<Banked>),
    >,
) {
    const DECAY_RATE: f32 = 2.0;
    let dt = time.delta_secs();
    let mut to_clear = Vec::new();

    for (entity, transform, kind, mut banking) in &mut agents {
        let pos = transform.translation.truncate();

        let mut active_pen = None;
        for (pen_e, pen_tf, dwell, pen, accepts) in &dwell_pens {
            if pen.locked {
                continue;
            }
            let center = pen_tf.translation.truncate();
            if pos.distance(center) >= dwell.radius {
                continue;
            }
            if accepts.is_some_and(|a| a.0 != *kind) {
                continue;
            }
            active_pen = Some(pen_e);
            break;
        }

        match (active_pen, banking.as_deref_mut()) {
            (Some(pen_e), Some(b)) if b.pen == pen_e => {
                b.time_in_pen += dt;
            }
            (Some(pen_e), Some(b)) => {
                b.pen = pen_e;
                b.time_in_pen = dt;
            }
            (Some(pen_e), None) => {
                commands.entity(entity).insert(Banking {
                    time_in_pen: dt,
                    pen: pen_e,
                });
            }
            (None, Some(b)) => {
                b.time_in_pen -= DECAY_RATE * dt;
                if b.time_in_pen <= 0.0 {
                    to_clear.push(entity);
                }
            }
            _ => {}
        }
    }

    for entity in to_clear {
        commands.entity(entity).remove::<Banking>();
    }
}

fn dwell_bank(
    mut commands: Commands,
    mut dwell_pens: Query<(Entity, &Transform, &mut Pen, &mut DwellPen)>,
    agents: Query<(Entity, &AgentKind, &Banking), (With<Agent>, Without<Banked>)>,
    agent_assets: Res<AgentAssets>,
    mut banked_events: MessageWriter<AgentsBanked>,
) {
    let mut rng = rand::rng();

    for (pen_entity, _pen_transform, mut pen, mut dwell) in &mut dwell_pens {
        if pen.locked {
            continue;
        }

        let ready: Vec<(Entity, AgentKind)> = agents
            .iter()
            .filter(|(_, _, b)| b.pen == pen_entity && b.time_in_pen >= dwell.time_required)
            .map(|(e, k, _)| (e, *k))
            .collect();

        for (agent, kind) in ready {
            let orbit_radius = pen.bound_radius * rng.random_range(0.45..0.82);
            bank_agent(
                &mut commands,
                agent,
                pen_entity,
                orbit_radius,
                &agent_assets,
            );
            dwell.banked += 1;
            banked_events.write(AgentsBanked {
                count: 1,
                pen: pen_entity,
                kind,
            });
        }

        pen.progress = dwell.banked as f32;

        if pen.progress >= pen.goal {
            pen.locked = true;
        }
    }
}

fn orbit_banked(
    time: Res<Time>,
    pens: Query<(&Transform, &Pen), With<Pen>>,
    mut banked: Query<(&Transform, &mut Velocity, &Banked), (Without<Pen>, With<Agent>)>,
) {
    const ORBIT_STRENGTH: f32 = 220.0;
    const SPRING: f32 = 140.0;
    const MAX_SPEED: f32 = 110.0;

    let dt = time.delta_secs();

    for (transform, mut velocity, banked) in &mut banked {
        let Ok((pen_transform, pen)) = pens.get(banked.pen) else {
            continue;
        };
        let center = pen_transform.translation.truncate();
        let pos = transform.translation.truncate();

        let mut from_center = pos - center;
        if from_center.length_squared() < 1.0 {
            from_center = Vec2::X;
        }
        let dist = from_center.length();
        let dir = from_center / dist;
        let tangent = Vec2::new(-dir.y, dir.x);

        let radial_error = dist - banked.orbit_radius;
        velocity.0 -= dir * SPRING * radial_error * dt;
        velocity.0 += tangent * ORBIT_STRENGTH * dt;

        if dist > pen.bound_radius * 0.92 {
            velocity.0 -= dir * radial_error.max(0.0) * 4.0 * dt;
        }

        velocity.0 = velocity.0.clamp_length_max(MAX_SPEED);
    }
}

fn detect_round_cleared(
    pens: Query<&Pen>,
    mut events: MessageWriter<RoundCleared>,
    mut was_cleared: Local<bool>,
) {
    let all_locked = !pens.is_empty() && pens.iter().all(|p| p.locked);

    if all_locked && !*was_cleared {
        events.write(RoundCleared);
        *was_cleared = true;
    }
    if !all_locked {
        *was_cleared = false;
    }
}
