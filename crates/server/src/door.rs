//! The way into the printer: where it is, its serial number, the access code, and the certificate that it has
//! shown.

use std::net::IpAddr;
use std::sync::Arc;

use tokio::sync::watch;

use crate::desk::Desk;
use crate::store::Printer;

/// `None` until somebody has typed the code and the serial number.
pub type Known = Option<Arc<Printer>>;

#[derive(Clone, Debug)]
pub struct Door {
    printer: Arc<watch::Sender<Known>>,
    /// Where the printer is, if that never changes. Then nobody has to type it.
    fixed: Option<IpAddr>,
    desk: Arc<Desk>,
}

/// What somebody has read from the printer's own screen.
#[derive(Clone, Copy)]
pub struct Typed<'a> {
    /// Empty for the one that is known.
    pub code: &'a str,
    pub serial: &'a str,
    pub address: Option<IpAddr>,
}

/// What became of something that was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    /// The code, the serial number or the address is missing.
    NotEnough,
    /// It was known already.
    AsBefore,
    New,
}

/// Whether both lead to the same printer with the same code.
pub fn same_way(one: Option<&Printer>, other: Option<&Printer>) -> bool {
    let way = |printer: &Printer| {
        (
            printer.serial.clone(),
            printer.code.clone(),
            printer.address,
            printer.certificate.clone(),
        )
    };
    one.map(way) == other.map(way)
}

impl Door {
    pub fn new(printer: Option<Printer>, fixed: Option<IpAddr>, desk: Arc<Desk>) -> Self {
        Self {
            printer: Arc::new(watch::Sender::new(printer.map(Arc::new))),
            fixed,
            desk,
        }
    }

    pub fn now(&self) -> Known {
        self.printer.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Known> {
        self.printer.subscribe()
    }

    /// Where `printer` is, or the one that is always at the same place.
    pub fn address(&self, printer: Option<&Printer>) -> Option<IpAddr> {
        self.fixed.or_else(|| printer?.address)
    }

    /// Whether somebody has to type where the printer is.
    pub fn wants_address(&self) -> bool {
        self.fixed.is_none()
    }

    /// Takes what was typed. With `anew` the next certificate that fits the serial number is trusted, as at
    /// the first time. Those who watch hear of it also when nothing is new, because somebody would like
    /// another try.
    pub fn enter(&self, typed: Typed<'_>, anew: bool) -> Entered {
        let Typed {
            code,
            serial,
            address,
        } = typed;
        let mut entered = Entered::NotEnough;
        self.change(|old| {
            let known = old.map_or("", |old| old.code.as_str());
            let code = if code.is_empty() { known } else { code };
            let missing = self.fixed.is_none() && address.is_none();
            if code.is_empty() || serial.is_empty() || missing {
                return None;
            }
            let same = old.filter(|old| old.serial == serial && !anew);
            let new = Printer {
                serial: serial.to_owned(),
                code: code.to_owned(),
                address: address.filter(|_| self.fixed.is_none()),
                certificate: same.and_then(|old| old.certificate.clone()),
                finished: old.is_some_and(|old| old.finished),
            };
            entered = if same_way(old, Some(&new)) {
                Entered::AsBefore
            } else {
                Entered::New
            };
            Some(new)
        });
        entered
    }

    /// The first login has worked, so from now on it is this certificate and no other.
    pub fn trust(&self, printer: &Printer, certificate: String) {
        self.change(|now| {
            // Unless somebody has typed something else in the meantime.
            now.filter(|now| *now == printer).map(|now| Printer {
                certificate: Some(certificate),
                ..now.clone()
            })
        });
    }

    pub fn finish(&self) {
        self.change(|now| {
            now.map(|now| Printer {
                finished: true,
                ..now.clone()
            })
        });
    }

    fn change(&self, change: impl FnOnce(Option<&Printer>) -> Option<Printer>) {
        let mut new = None;
        self.printer.send_if_modified(|printer| {
            new = change(printer.as_deref()).map(Arc::new);
            if new.is_some() {
                printer.clone_from(&new);
            }
            new.is_some()
        });
        if let Some(new) = new {
            self.desk.write("the way into the printer", move |store| {
                store.keep_printer(&new)
            });
        }
    }
}
