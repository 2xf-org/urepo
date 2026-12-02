//! Simulated HTTP services, in-flight exchanges, and reply fault injection.

use std::any::Any;
use std::collections::BTreeMap;
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::clock::Timestamp;
use crate::error::{Error, Result};
use crate::http::{Request, Response};
use crate::sim::faults::Chance;
use crate::sim::service::Service;
use crate::sim::split_mix::SplitMix;
use crate::sim::timers::{Event, Ticket, Timers};
use crate::sim::trace::Describe;

/// A service and the URL prefix it answers.
pub(crate) struct Mount {
    pub(crate) prefix: String,
    pub(crate) service: Box<dyn Service>,
}

/// How a request goes wrong.
#[derive(Clone, Copy)]
enum Mishap {
    /// It never reaches the service, and the sender gets an error.
    Refused,
    /// It never reaches the service, and no reply ever comes.
    Dropped,
    /// The service answers, and the sender gets an error.
    Reset,
    /// The service answers, and no reply ever comes.
    Lost,
}

/// In-flight HTTP request, optional injected fault, and pending or delivered response.
struct Exchange {
    request: Request,
    mishap: Option<Mishap>,
    /// The reply on its way back.
    answer: Option<Result<Response>>,
    /// The reply that arrived.
    reply: Option<Result<Response>>,
    waker: Option<Waker>,
}

/// Mounted HTTP services and active exchanges in the simulated world.
#[derive(Default)]
pub(crate) struct Network {
    pub(crate) services: Vec<Mount>,
    exchanges: BTreeMap<u64, Exchange>,
}

impl Network {
    pub(crate) fn serve(&mut self, prefix: String, service: Box<dyn Service>) {
        self.services.push(Mount { prefix, service });
    }

    pub(crate) fn service_mut<S: Service>(&mut self, prefix: &str) -> Option<&mut S> {
        let mount = self
            .services
            .iter_mut()
            .find(|mount| mount.prefix == prefix)?;
        let service: &mut dyn Any = mount.service.as_mut();
        service.downcast_mut()
    }

    pub(crate) fn send(
        &mut self,
        request: Request,
        clock: Duration,
        reply_fault: Chance,
        faulting: &mut SplitMix,
        schedule: &mut SplitMix,
        timers: &mut Timers,
    ) -> Ticket {
        let id = timers.allocate();
        let mishap = if faulting.happens(reply_fault) {
            Some(match faulting.below(4) {
                0 => Mishap::Refused,
                1 => Mishap::Dropped,
                2 => Mishap::Reset,
                _ => Mishap::Lost,
            })
        } else {
            None
        };
        let exchange = Exchange {
            request,
            mishap,
            answer: None,
            reply: None,
            waker: None,
        };
        self.exchanges.insert(id, exchange);
        let latency = schedule.millis(1, 50);
        timers.schedule_at(clock, clock + latency, Event::Arrive(id));
        Ticket { id }
    }

    pub(crate) fn poll(
        &mut self,
        ticket: Ticket,
        killed: bool,
        waker: &Waker,
    ) -> Poll<Result<Response>> {
        match self.exchanges.get_mut(&ticket.id) {
            Some(exchange) if !killed => {
                if let Some(reply) = exchange.reply.take() {
                    self.exchanges.remove(&ticket.id);
                    return Poll::Ready(reply);
                }
                exchange.waker = Some(waker.clone());
                Poll::Pending
            }
            _ => Poll::Pending,
        }
    }

    pub(crate) fn arrive(
        &mut self,
        id: u64,
        clock: Duration,
        at: Timestamp,
        schedule: &mut SplitMix,
        timers: &mut Timers,
    ) -> String {
        let exchange = self
            .exchanges
            .get_mut(&id)
            .expect("an exchange's timer outlives it only until cancel");
        let url = exchange.request.url.clone();
        let call = format!("arrive {} {url}", exchange.request.method.as_str());
        let network = |reason: &str| Error::Network {
            url: url.clone(),
            reason: format!("{reason} (simulated)"),
        };
        let (answer, text) = match exchange.mishap {
            Some(Mishap::Refused | Mishap::Dropped) => (None, format!("{call} -> not delivered")),
            _ => {
                let answer = answer(&mut self.services, &exchange.request, at);
                let text = format!("{call} -> {}", answer.describe());
                (Some(answer), text)
            }
        };
        let reply = match (exchange.mishap, answer) {
            (None, answer) => answer,
            (Some(Mishap::Refused), _) => Some(Err(network("connection refused"))),
            (Some(Mishap::Reset), _) => Some(Err(network("connection reset"))),
            (Some(Mishap::Dropped | Mishap::Lost), _) => None,
        };
        let Some(reply) = reply else {
            return format!("{text}; no reply will come");
        };
        exchange.answer = Some(reply);
        let latency = schedule.millis(1, 50);
        timers.schedule_at(clock, clock + latency, Event::Reply(id));
        text
    }

    pub(crate) fn reply(&mut self, id: u64, wakers: &mut Vec<Waker>) -> String {
        let exchange = self
            .exchanges
            .get_mut(&id)
            .expect("an exchange's timer outlives it only until cancel");
        let reply = exchange
            .answer
            .take()
            .expect("a reply is scheduled with its answer");
        let text = format!(
            "reply {} {} -> {}",
            exchange.request.method.as_str(),
            exchange.request.url,
            reply.describe()
        );
        exchange.reply = Some(reply);
        wakers.extend(exchange.waker.take());
        text
    }

    pub(crate) fn cancel(&mut self, id: u64) {
        self.exchanges.remove(&id);
    }

    pub(crate) fn clear_exchanges(&mut self) {
        self.exchanges.clear();
    }
}

/// The answer of the service with the longest prefix of the request's URL.
fn answer(services: &mut [Mount], request: &Request, at: Timestamp) -> Result<Response> {
    let mount = services
        .iter_mut()
        .filter(|mount| request.url.starts_with(&mount.prefix))
        .max_by_key(|mount| mount.prefix.len());
    match mount {
        Some(mount) => Ok(mount.service.answer(request, at)),
        None => Err(Error::Network {
            url: request.url.clone(),
            reason: "no service answers this address".to_owned(),
        }),
    }
}
