wit_bindgen::generate!({ path: "wit", world: "provider" });

use anilili::provider::{host, types::{MediaStream, Request}};
mod scraper;

struct Component;

impl Guest for Component {
    fn info() -> ProviderInfo { scraper::info() }
    fn servers(query: Query) -> Result<Vec<Server>, String> { Ok(scraper::servers(&query)) }
}

export!(Component);
