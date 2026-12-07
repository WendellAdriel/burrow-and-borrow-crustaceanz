use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Arena {
    /// Where viewers land: the Burrow & Borrow client.
    #[env("CLIENT_URL", default = "https://burrow-and-borrow.laravel.cloud")]
    pub client_url: String,

    /// Shared with the Gopherz server to authenticate the server-to-server link.
    #[env("ARENA_LINK_SECRET")]
    pub link_secret: Option<String>,

    /// The troops Crustaceanz always keeps alive.
    #[env("WAR_BASE_TROOPS", default = 20)]
    pub base_troops: usize,

    /// The cap on Crustaceanz troops alive at once; viewers add reinforcements up to it.
    #[env("WAR_MAX_TROOPS", default = 200)]
    pub max_troops: usize,

    /// The viewer sockets one IP address may hold at once.
    #[env("ARENA_MAX_PER_IP", default = 20)]
    pub max_per_address: usize,

    /// The viewer sockets open at once.
    #[env("WAR_MAX_VIEWERS", default = 500)]
    pub max_viewers: usize,
}
