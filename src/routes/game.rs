use laravel::prelude::*;

use crate::http::handlers::{game_socket, home, link};

pub fn routes(route: &mut Router) {
    route.get("/", home::show);
    route.get("/ws", game_socket::show);
    route.get("/link", link::show);

    route.fallback(async || laravel::abort(404));
}
