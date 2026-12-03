wit_bindgen::generate!({ path: "wit", world: "provider" });

use anilili::provider::host;
use anilili::provider::types::{MediaStream, Request};
mod scraper;

struct Component;

impl Guest for Component {
    fn info() -> ProviderInfo { scraper::info() }
    fn servers(query: Query) -> Result<Vec<Server>, String> { Ok(scraper::servers(&query)) }
    fn servers_v2(query: Query) -> Result<Vec<ServerV2>, String> { Ok(scraper::servers_v2(&query)) }
}

export!(Component);