use bevy::prelude::*;

use crate::AppSet;
use crate::agent::AgentKind;
use crate::roller::{roll_next_round, RollerTuning, RoundPlan, RunSeed, SeenInteractions};

pub struct GamePlugin;

pub const MAX_ROUNDS: u32 = 12;

#[derive(States, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum GameState {
    #[default]
    MainMenu,
    Playing,
    GameOver,
    Won,
}

#[derive(Resource)]
pub struct Round {
    pub current: u32,
}

impl Default for Round {
    fn default() -> Self {
        Self { current: 1 }
    }
}

#[derive(Message)]
pub struct StartRound {
    pub round: u32,
}

#[derive(Message)]
pub struct RoundCleared;

#[derive(Resource)]
pub struct RoundDifficulty {
    /// Free (unbanked) agents to aim for.
    pub target_population: usize,
    /// Max agents spawned per second while below target.
    pub max_spawn_rate: f32,
    pub threshold_goal: f32,
    pub dwell_goal: f32,
    pub duration_secs: f32,
}

pub fn difficulty_for_round(round: u32) -> RoundDifficulty {
    difficulty_for_round_scaled(round, 1.0, 0.2)
}

pub fn difficulty_for_plan(round: u32, plan: &RoundPlan) -> RoundDifficulty {
    difficulty_for_round_scaled(round, plan.pop_mult, plan.intensity)
}

fn difficulty_for_round_scaled(round: u32, pop_mult: f32, intensity: f32) -> RoundDifficulty {
    let t = (round.saturating_sub(1) as f32) / (MAX_ROUNDS - 1) as f32;
    let target = ((120.0 + t * 280.0) * pop_mult).round() as usize;
    let threshold = (8.0 + intensity * 20.0).round().max(6.0);
    RoundDifficulty {
        target_population: target.max(40),
        max_spawn_rate: (18.0 + intensity * 30.0) * pop_mult.max(1.0),
        threshold_goal: threshold,
        dwell_goal: (threshold * 1.4).ceil(),
        duration_secs: (90.0 - round as f32 * 1.5).max(70.0),
    }
}

/// Live count of free (unbanked) agents — drives the self-regulating spawner.
#[derive(Resource, Default)]
pub struct ActivePopulation(pub usize);

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(WorldBounds::default());
        app.insert_resource(Score::default());
        app.insert_resource(Round::default());
        app.insert_resource(RoundTimer::new(60.0));
        app.insert_resource(ActivePopulation::default());

        app.add_message::<AgentsBanked>();
        app.add_message::<StartRound>();
        app.add_message::<RoundCleared>();

        app.init_state::<GameState>();

        app.add_systems(Update, update_world_bounds.in_set(AppSet::Input));
        app.add_systems(
            Update,
            start_game_input.run_if(in_state(GameState::MainMenu)),
        );
        app.add_systems(
            Update,
            restart_input.run_if(in_state(GameState::Won).or_else(in_state(GameState::GameOver))),
        );
        // StartRound is emitted by RollerPlugin::roll_on_enter_playing
        app.add_systems(
            Update,
            (
                count_active_population,
                tick_round,
                score_bankings,
                handle_round_cleared,
            )
                .run_if(in_state(GameState::Playing)),
        );
    }
}

#[derive(Message)]
pub struct AgentsBanked {
    pub count: usize,
    pub pen: Entity,
    pub kind: AgentKind,
}

#[derive(Resource, Default)]
pub struct WorldBounds {
    pub min: Vec2,
    pub max: Vec2,
}

#[derive(Resource)]
pub struct RoundTimer(pub Timer);

impl RoundTimer {
    pub fn new(secs: f32) -> Self {
        Self(Timer::from_seconds(secs, TimerMode::Once))
    }

    pub fn reset(&mut self, secs: f32) {
        self.0 = Timer::from_seconds(secs, TimerMode::Once);
    }
}

#[derive(Resource, Default)]
pub struct Score(pub u32);

fn start_game_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut next_state: ResMut<NextState<GameState>>,
    mut round: ResMut<Round>,
    mut score: ResMut<Score>,
    mut timer: ResMut<RoundTimer>,
    mut seed: ResMut<RunSeed>,
    mut seen: ResMut<SeenInteractions>,
) {
    if keys.just_pressed(KeyCode::Space) {
        *round = Round::default();
        score.0 = 0;
        seed.0 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0xBEEF);
        seen.0.clear();
        timer.reset(difficulty_for_round(1).duration_secs);
        next_state.set(GameState::Playing);
    }
}

fn restart_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut next_state: ResMut<NextState<GameState>>,
) {
    if keys.just_pressed(KeyCode::Space) {
        next_state.set(GameState::MainMenu);
    }
}

fn update_world_bounds(
    window: Single<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mut bounds: ResMut<WorldBounds>,
) {
    let (cam, cam_tf) = *camera;
    let w = window.width();
    let h = window.height();
    let (Ok(top_left), Ok(bottom_right)) = (
        cam.viewport_to_world_2d(cam_tf, Vec2::new(0.0, 0.0)),
        cam.viewport_to_world_2d(cam_tf, Vec2::new(w, h)),
    ) else {
        return;
    };
    bounds.min = top_left.min(bottom_right);
    bounds.max = top_left.max(bottom_right);
}

fn count_active_population(
    free: Query<(), (With<crate::agent::Agent>, Without<crate::pens::Banked>)>,
    mut pop: ResMut<ActivePopulation>,
) {
    pop.0 = free.iter().count();
}

fn score_bankings(mut banked_events: MessageReader<AgentsBanked>, mut score: ResMut<Score>) {
    for event in banked_events.read() {
        let base = event.count as u32 * event.count as u32;
        let multiplier = event.kind.stats().score_multiplier;
        score.0 += (base as f32 * multiplier).round() as u32;
    }
}

fn tick_round(
    time: Res<Time>,
    mut timer: ResMut<RoundTimer>,
    mut next_state: ResMut<NextState<GameState>>,
) {
    timer.0.tick(time.delta());

    if timer.0.just_finished() {
        next_state.set(GameState::GameOver);
    }
}

fn handle_round_cleared(
    mut cleared: MessageReader<RoundCleared>,
    mut round: ResMut<Round>,
    mut timer: ResMut<RoundTimer>,
    mut start_round: MessageWriter<StartRound>,
    mut next_state: ResMut<NextState<GameState>>,
    mut plan: ResMut<RoundPlan>,
    seed: Res<RunSeed>,
    mut seen: ResMut<SeenInteractions>,
    tuning: Res<RollerTuning>,
) {
    if cleared.read().next().is_none() {
        return;
    }

    if round.current >= MAX_ROUNDS {
        next_state.set(GameState::Won);
        return;
    }

    round.current += 1;
    *plan = roll_next_round(round.current, seed.0, &mut seen, &tuning);
    info!("Rolled round {} (seed {})", round.current, seed.0);
    let diff = difficulty_for_round(round.current);
    timer.reset(diff.duration_secs);
    start_round.write(StartRound {
        round: round.current,
    });
}
