// Requests to the presence service. The global host answers some tenants with a 301 to a regional
// one (https://noam.presence.teams.microsoft.com). The shared client doesn't follow redirects, and
// a client that does would turn a 301'd POST into a GET, so the request is sent again as it was.

use reqwest::{RequestBuilder, Response};

const HOST: &str = "presence.teams.microsoft.com";

pub async fn send(url: &str, request: impl Fn(&str) -> RequestBuilder) -> Result<Response, reqwest::Error> {
    let res = request(url).send().await?;
    if !res.status().is_redirection() {
        return Ok(res);
    }
    let target = res
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|location| location.to_str().ok())
        .and_then(regional_url);
    match target {
        Some(target) => request(&target).send().await,
        None => Ok(res),
    }
}

// The request carries the user's token, so only the presence service's own hosts are followed
fn regional_url(location: &str) -> Option<String> {
    let url = url::Url::parse(location).ok()?;
    let host = url.host_str()?;
    let is_presence = host == HOST || host.strip_suffix(HOST).is_some_and(|region| region.ends_with('.'));
    (url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && is_presence)
        .then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn follows_only_presence_hosts() {
        let regional = "https://noam.presence.teams.microsoft.com/v1/me/forceavailability/?redirect=1";
        assert_eq!(regional_url(regional).as_deref(), Some(regional));
        for location in [
            "http://noam.presence.teams.microsoft.com/v1/",
            "https://noam.presence.teams.microsoft.com.evil.example/v1/",
            "https://evilpresence.teams.microsoft.com/v1/",
            "https://noam.presence.teams.microsoft.com:8443/v1/",
            "https://user@noam.presence.teams.microsoft.com/v1/",
            "/v1/me/forceavailability/",
        ] {
            assert_eq!(regional_url(location), None, "{location}");
        }
    }

    // A redirect elsewhere comes back as it is: an error to the caller, and no second request
    #[tokio::test]
    async fn does_not_send_the_token_to_other_hosts() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            stream
                .write_all(b"HTTP/1.1 301 Moved\r\nLocation: https://evil.example/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let sent = std::cell::RefCell::new(Vec::new());
        let res = send(&url, |url| {
            sent.borrow_mut().push(url.to_string());
            client.put(url)
        })
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(res.status(), 301);
        assert_eq!(*sent.borrow(), [url]);
    }
}
