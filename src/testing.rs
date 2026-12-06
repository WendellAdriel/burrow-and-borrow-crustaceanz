use laravel::Application;
use laravel::foundation::ApplicationBuilder;

pub const CLIENT_URL: &str = "https://burrow-and-borrow.test";
pub const LINK_SECRET: &str = "test-link-secret";

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    crate::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
        ("APP_ENV", "testing"),
        ("APP_DEBUG", "true"),
        ("APP_KEY", "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="),
        ("CLIENT_URL", CLIENT_URL),
        ("ARENA_LINK_SECRET", LINK_SECRET),
        ("OTEL_SDK_DISABLED", "true"),
    ])
}
