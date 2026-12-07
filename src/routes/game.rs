use laravel::prelude::*;

use crate::http::handlers::{game_socket, home, link, stats, troops};

pub fn routes(route: &mut Router) {
    route.get("/", home::show);
    route.get("/ws", game_socket::show);
    route.get("/link", link::show);
    route.get("/link/probe", link::probe);
    route.get("/stats", stats::show);
    route.post("/troops", troops::store);

    route.fallback(async || laravel::abort(404));
}
