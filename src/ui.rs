use bevy::prelude::*;

use crate::game::{GameState, Round, RoundTimer, Score};

pub struct UiPlugin;

#[derive(Component)]
struct ScoreText;
#[derive(Component)]
struct RoundText;
#[derive(Component)]
struct TimerFill;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_hud);
        app.add_systems(
            Update,
            (update_score_text, update_round_text, update_timer_bar),
        );
        app.add_systems(OnEnter(GameState::Won), show_win_overlay);
        app.add_systems(OnEnter(GameState::GameOver), show_game_over_overlay);
        app.add_systems(
            OnExit(GameState::Won),
            (despawn_overlay::<WinOverlay>, despawn_overlay::<GameOverOverlay>),
        );
        app.add_systems(
            OnExit(GameState::GameOver),
            (despawn_overlay::<WinOverlay>, despawn_overlay::<GameOverOverlay>),
        );
    }
}

#[derive(Component)]
struct WinOverlay;
#[derive(Component)]
struct GameOverOverlay;

fn setup_hud(mut commands: Commands) {
    commands
        .spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Px(60.0),
            position_type: PositionType::Absolute,
            top: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|parent| {
            parent.spawn((
                Text::new("Score: 0"),
                ScoreText,
            ));
            parent.spawn((
                Text::new("Round: 1 / 12"),
                RoundText,
            ));
            parent
                .spawn(Node {
                    width: Val::Percent(80.0),
                    height: Val::Px(12.0),
                    ..default()
                })
                .with_children(|track| {
                    track.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.3, 0.8, 0.4)),
                        TimerFill,
                    ));
                });
        });
}

fn update_score_text(score: Res<Score>, mut text: Query<&mut Text, With<ScoreText>>) {
    if score.is_changed() {
        for mut t in &mut text {
            *t = Text::new(format!("Score: {}", score.0));
        }
    }
}

fn update_round_text(round: Res<Round>, mut text: Query<&mut Text, With<RoundText>>) {
    if round.is_changed() {
        for mut t in &mut text {
            *t = Text::new(format!("Round: {} / {}", round.current, crate::game::MAX_ROUNDS));
        }
    }
}

fn update_timer_bar(timer: Res<RoundTimer>, mut fill: Query<&mut Node, With<TimerFill>>) {
    let remaining = timer.0.fraction_remaining();
    for mut node in &mut fill {
        node.width = Val::Percent(remaining * 100.0);
    }
}

fn show_win_overlay(mut commands: Commands) {
    spawn_overlay(&mut commands, "You Win! Press Space to restart", WinOverlay);
}

fn show_game_over_overlay(mut commands: Commands) {
    spawn_overlay(
        &mut commands,
        "Time's Up! Press Space to restart",
        GameOverOverlay,
    );
}

fn spawn_overlay(commands: &mut Commands, message: &str, marker: impl Component) {
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            marker,
        ))
        .with_children(|parent| {
            parent.spawn(Text::new(message));
        });
}

fn despawn_overlay<T: Component>(mut commands: Commands, query: Query<Entity, With<T>>) {
    for entity in &query {
        commands.entity(entity).despawn();
    }
}
