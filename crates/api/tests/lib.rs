use super::*;

#[test]
fn the_default_address_is_the_local_site_in_a_debug_build_unless_the_build_names_one() {
    match option_env!("LODESTONE_API_URL").map(str::trim) {
        Some(url) if !url.is_empty() => assert_eq!(default_base_url(), url),
        _ if cfg!(debug_assertions) => assert_eq!(default_base_url(), "http://localhost:8000/api"),
        _ => assert_eq!(default_base_url(), "https://lodestonelauncher.com/api"),
    }
}
