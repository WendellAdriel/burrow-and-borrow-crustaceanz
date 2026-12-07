use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;

use crate::arena::{Clock, Game, Limits, TICK_RATE};
use crate::config::arena::Arena;
use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_routing(|routing, _| {
            routing.routes(routes::game::routes).health("/up");
        })
        .with_services(|app| {
            app.singleton(async |app| {
                let arena = app.config().section::<Arena>();
                let limits = Limits {
                    base_troops: arena.base_troops,
                    max_troops: arena.max_troops,
                    max_per_address: arena.max_per_address,
                    max_viewers: arena.max_viewers,
                };

                Ok(Game::new(limits, Clock::system())?)
            });
        })
        .with_ticks(|ticks, _| {
            ticks
                .every((1000 / i64::from(TICK_RATE)).milliseconds(), step)
                .name("arena-step")
                .when(|host| host.is_server());
            ticks
                .every(1.seconds(), measure)
                .name("arena-meter")
                .immediately()
                .when(|host| host.is_server());
        })
}

pub fn create() -> Application {
    configure().create()
}

async fn step(game: Inject<Game>) {
    std::sync::Arc::<Game>::from(game).step();
}

async fn measure(game: Inject<Game>) -> laravel::Result<()> {
    Ok(game.measure()?)
}
