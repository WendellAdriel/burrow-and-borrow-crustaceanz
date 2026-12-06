use laravel::config::Section;
use laravel::prelude::*;

use crate::config::arena::Arena;

pub async fn show(arena: Section<Arena>) -> Redirect {
    Redirect::to(arena.client_url.clone())
}
