use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Arena {
    /// Where players land: the Burrow & Borrow client.
    #[env("CLIENT_URL", default = "https://burrow-and-borrow.laravel.cloud")]
    pub client_url: String,

    /// Shared with the Gopherz server to authenticate the server-to-server link.
    #[env("ARENA_LINK_SECRET")]
    pub link_secret: Option<String>,
}
