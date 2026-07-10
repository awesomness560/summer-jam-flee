use bevy::prelude::*;

use crate::AppSet;
use crate::agent::AgentKind;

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
    pub agent_count: usize,
    pub pen_capacity: f32,
    pub duration_secs: f32,
    pub spawn_duration_secs: f32,
    pub spawn_burst_fraction: f32,
}

pub fn difficulty_for_round(round: u32) -> RoundDifficulty {
    RoundDifficulty {
        agent_count: 2500 + round as usize * 150,
        pen_capacity: (700.0 - round as f32 * 25.0).max(400.0),
        duration_secs: (65.0 - round as f32 * 2.0).max(40.0),
        spawn_duration_secs: (25.0 - round as f32).max(12.0),
        spawn_burst_fraction: (0.8 - round as f32 * 0.01).max(0.65),
    }
}

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(WorldBounds::default());
        app.insert_resource(Score::default());
        app.insert_resource(Round::default());
        app.insert_resource(RoundTimer::new(60.0));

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
        app.add_systems(
            OnEnter(GameState::Playing),
            |mut start: MessageWriter<StartRound>, round: Res<Round>| {
                start.write(StartRound {
                    round: round.current,
                });
            },
        );
        app.add_systems(
            Update,
            (tick_round, score_bankings, handle_round_cleared).run_if(in_state(GameState::Playing)),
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
) {
    if keys.just_pressed(KeyCode::Space) {
        *round = Round::default();
        score.0 = 0;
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
) {
    if cleared.read().next().is_none() {
        return;
    }

    if round.current >= MAX_ROUNDS {
        next_state.set(GameState::Won);
        return;
    }

    round.current += 1;
    let diff = difficulty_for_round(round.current);
    timer.reset(diff.duration_secs);
    start_round.write(StartRound {
        round: round.current,
    });
}
