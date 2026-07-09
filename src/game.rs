use bevy::prelude::*;

use crate::AppSet;

pub struct GamePlugin;

#[derive(States, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum GameState {
    #[default]
    MainMenu,
    Playing,
    GameOver,
}

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(WorldBounds::default());
        app.insert_resource(Score::default());
        app.insert_resource(RoundTimer(Timer::from_seconds(60.0, TimerMode::Once)));

        app.add_message::<AgentsBanked>();

        app.init_state::<GameState>();

        app.add_systems(Startup, setup_hud);
        app.add_systems(Update, update_world_bounds.in_set(AppSet::Input));
        app.add_systems(
            Update,
            start_game_input.run_if(in_state(GameState::MainMenu)),
        );
        app.add_systems(
            Update,
            (
                tick_round,
                score_bankings,
                update_score_text,
                update_timer_bar,
            ),
        );
    }
}

#[derive(Message)]
pub struct AgentsBanked {
    pub count: usize,
    pub pen: Entity,
}

#[derive(Resource, Default)]
pub struct WorldBounds {
    pub min: Vec2,
    pub max: Vec2,
}

#[derive(Resource)]
struct RoundTimer(Timer);

#[derive(Resource, Default)]
struct Score(u32);

#[derive(Component)]
struct ScoreText;
#[derive(Component)]
struct TimerFill;

fn start_game_input(keys: Res<ButtonInput<KeyCode>>, mut next_state: ResMut<NextState<GameState>>) {
    if keys.just_pressed(KeyCode::Space) {
        next_state.set(GameState::Playing);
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
    // convert the two opposite viewport corners to world space
    let (Ok(top_left), Ok(bottom_right)) = (
        cam.viewport_to_world_2d(cam_tf, Vec2::new(0.0, 0.0)),
        cam.viewport_to_world_2d(cam_tf, Vec2::new(w, h)),
    ) else {
        return;
    };
    // corners aren't guaranteed min/max ordered (y flips), so normalize:
    bounds.min = top_left.min(bottom_right);
    bounds.max = top_left.max(bottom_right);
}

fn score_bankings(mut banked_events: MessageReader<AgentsBanked>, mut score: ResMut<Score>) {
    for event in banked_events.read() {
        let points = event.count as u32 * event.count as u32;
        score.0 += points;
    }
}

fn tick_round(
    time: Res<Time>,
    mut round: ResMut<RoundTimer>,
    mut next_state: ResMut<NextState<GameState>>,
) {
    round.0.tick(time.delta());

    if round.0.just_finished() {
        next_state.set(GameState::GameOver);
        info!("Round Ended");
    }
}

fn update_score_text(score: Res<Score>, mut text: Query<&mut Text, With<ScoreText>>) {
    if score.is_changed() {
        for mut t in &mut text {
            *t = Text::new(format!("Score: {}", score.0));
        }
    }
}

fn update_timer_bar(round: Res<RoundTimer>, mut fill: Query<&mut Node, With<TimerFill>>) {
    let remaining = round.0.fraction_remaining(); // 1.0 -> 0.0 over the round
    for mut node in &mut fill {
        node.width = Val::Percent(remaining * 100.0);
    }
}

fn setup_hud(mut commands: Commands) {
    commands
        .spawn(Node {
            width: Val::Percent(100.0), // full window width
            height: Val::Px(40.0),
            position_type: PositionType::Absolute, // pin to a screen edge
            top: Val::Px(0.0),
            flex_direction: FlexDirection::Column, // stack children vertically
            align_items: AlignItems::Center,       // center them horizontally
            ..default()
        })
        .with_children(|parent| {
            // SCORE text
            parent.spawn((
                Text::new("Score: 0"),
                ScoreText, // marker so a system can find & update it
            ));
            // TIMER bar: an outer track containing an inner fill
            parent
                .spawn(Node {
                    width: Val::Percent(80.0),
                    height: Val::Px(12.0),
                    ..default()
                })
                .with_children(|track| {
                    track.spawn((
                        Node {
                            width: Val::Percent(100.0), // starts full, shrinks over round
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.3, 0.8, 0.4)),
                        TimerFill, // marker so a system can set its width
                    ));
                });
        });
}
