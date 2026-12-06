use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Arena {
    /// Where players land: the Burrow & Borrow client.
    #[env("CLIENT_URL", default = "https://burrow-and-borrow.laravel.cloud")]
    pub client_url: String,

    /// Shared with the Gopherz server to authenticate the server-to-server link.
    #[env("ARENA_LINK_SECRET")]
    pub link_secret: Option<String>,

    /// The headcount bots keep Crustaceanz at; each human replaces one bot.
    #[env("ARENA_BOTS_PER_SIDE", default = 20)]
    pub bots_per_side: usize,

    /// The humans connected at once.
    #[env("ARENA_MAX_PLAYERS", default = 40)]
    pub max_players: usize,

    /// The sockets one IP address may hold at once.
    #[env("ARENA_MAX_PER_IP", default = 20)]
    pub max_per_address: usize,
}
