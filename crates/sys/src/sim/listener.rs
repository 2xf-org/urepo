//! A simulated listener: a service at a loopback address that calls a handler.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use crate::clock::Timestamp;
use crate::error::{Error, Result};
use crate::http::{Request, Response};
use crate::serve::Handler;
use crate::sim::network::Mount;
use crate::sim::service::Service;
use crate::sim::state::{Shared, State};

/// The first port the simulated machine hands out when asked for port 0.
const FIRST_FREE_PORT: u16 = 49_152;

/// Answers the requests sent to `http://127.0.0.1:<port>/` with a handler,
/// which sees the request's target as a server does, without the origin.
struct Listening {
    prefix: String,
    handler: Handler,
}

impl Service for Listening {
    /// The handler sees header names in lower case, as the real listener
    /// gives them.
    fn answer(&mut self, request: &Request, _at: Timestamp) -> Response {
        let mut target = request.clone();
        target.url = target.url[self.prefix.len() - 1..].to_owned();
        for (name, _) in &mut target.headers {
            name.make_ascii_lowercase();
        }
        (self.handler)(&target)
    }
}

fn prefix_of(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

impl State {
    /// Mounts `handler` on `port`, or on the first free port for 0, and says
    /// which port it got.
    pub(crate) fn listen(&mut self, port: u16, handler: Handler) -> Result<u16> {
        let taken = |port: u16| {
            let prefix = prefix_of(port);
            self.network
                .services
                .iter()
                .any(|mount| mount.prefix == prefix)
        };
        let port = if port == 0 {
            (FIRST_FREE_PORT..=u16::MAX)
                .find(|port| !taken(*port))
                .ok_or_else(|| Error::Network {
                    url: "127.0.0.1".to_owned(),
                    reason: "cannot listen: every port is taken".to_owned(),
                })?
        } else if taken(port) {
            return Err(Error::Network {
                url: format!("127.0.0.1:{port}"),
                reason: "cannot listen: the address is in use".to_owned(),
            });
        } else {
            port
        };
        let prefix = prefix_of(port);
        self.network.services.push(Mount {
            prefix: prefix.clone(),
            service: Box::new(Listening { prefix, handler }),
        });
        Ok(port)
    }

    /// Stops listening on `port`.
    fn close(&mut self, port: u16) {
        let prefix = prefix_of(port);
        self.network.services.retain(|mount| mount.prefix != prefix);
    }
}

/// The future of a listener: pending until it is dropped, which closes the
/// port.
pub(crate) struct Serve {
    pub(crate) shared: Arc<Shared>,
    pub(crate) port: u16,
}

impl Future for Serve {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<()> {
        Poll::Pending
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.close(self.port);
        }
    }
}
