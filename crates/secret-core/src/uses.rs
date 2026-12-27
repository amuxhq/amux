use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// How many calls of one agent wait for its person at once. More than anybody
/// would read, and they are all on the agent's row.
pub const MOST_WAITING: usize = 16;

/// Names one request, at random.
pub type RequestId = [u8; 16];

/// What a call does with its keys, and so which answer covers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// Reads from the website, which is its host, and its port where that is
    /// not 443.
    Reads { site: String },
    /// A GraphQL query to this address, which reads.
    Queries { site: String, url: String },
    /// May change something at the website. `queries` is its address where it
    /// is GraphQL.
    Changes {
        site: String,
        queries: Option<String>,
    },
    /// Starts a program with the keys.
    Runs,
}

/// Which secret a call asks for. The person may give another than it names, so
/// what is asked for by the same words later is the one they gave.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Which {
    /// The saved one of exactly this name.
    Saved(String),
    /// One that isn't saved, by what the agent calls it.
    New(String),
}

/// A key as its person gave it.
pub trait Given: Clone {
    /// The name of the secret it is of, by which the agent may ask for it from
    /// then on.
    fn name(&self) -> &str;
}

/// Something that takes keys.
pub trait Call: Clone {
    fn need(&self) -> Need;
    /// Whether `other` asks for exactly this, whenever it was asked and
    /// whatever reason it gives.
    fn same(&self, other: &Self) -> bool;
    /// The secrets it takes, each with what stands for it in the call.
    fn secrets(&self) -> impl Iterator<Item = (&str, Which)>;
}

/// A call to make now, with a key for each of its placeholders.
#[derive(Clone, Debug, PartialEq)]
pub struct Do<C, K> {
    pub id: RequestId,
    pub call: C,
    pub keys: BTreeMap<String, K>,
}

/// What asking came to.
#[derive(Debug, PartialEq)]
pub enum Asked<K> {
    /// An earlier answer covers it: make it now, with these.
    Covered(BTreeMap<String, K>),
    Waits,
    /// The same call waits already, as this request.
    WaitsAlready(RequestId),
    /// [`MOST_WAITING`] wait.
    TooMany,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotAllowed {
    #[error("it was answered or taken back already")]
    NotWaiting,
    #[error("there is no key for {0}")]
    NoKey(String),
}

/// What reading is open, and with which keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Open<K> {
    site: String,
    /// GraphQL queries to this address; any read of the website where None.
    queries: Option<String>,
    keys: Vec<(Which, K)>,
    /// The answered call that opened it. It is open until the agent is done
    /// with what came of that one, whatever else it was used for.
    by: RequestId,
}

impl<K> Open<K> {
    fn covers(&self, need: &Need) -> bool {
        match need {
            Need::Reads { site } => self.queries.is_none() && self.site == *site,
            Need::Queries { site, url } => self.site == *site && self.queries.as_ref() == Some(url),
            Need::Changes { .. } | Need::Runs => false,
        }
    }
}

/// The calls of an agent that are not over, each oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calls<C> {
    /// For an answer.
    pub waiting: Vec<(RequestId, C)>,
    /// Allowed after they waited, and not done.
    pub doing: Vec<(RequestId, C)>,
    /// Refused, and the agent hasn't been told.
    pub refused: Vec<(RequestId, C)>,
}

impl<C> Default for Calls<C> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            doing: Vec::new(),
            refused: Vec::new(),
        }
    }
}

/// What one agent asked for, and may do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Uses<C, K> {
    calls: Calls<C>,
    open: Vec<Open<K>>,
}

impl<C, K> Default for Uses<C, K> {
    fn default() -> Self {
        Self {
            calls: Calls::default(),
            open: Vec::new(),
        }
    }
}

impl<C: Call, K: Given> Uses<C, K> {
    /// Takes the calls as they were written down, which is where they are
    /// kept.
    pub fn restore(&mut self, calls: Calls<C>) {
        self.calls = calls;
    }

    pub fn calls(&self) -> &Calls<C> {
        &self.calls
    }

    /// The websites it can read from, each with the keys it reads with.
    pub fn reading(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &K>)> {
        self.open
            .iter()
            .map(|open| (open.site.as_str(), open.keys.iter().map(|(_, key)| key)))
    }

    /// The agent asks for `call`, which is `id` if it has to wait.
    pub fn ask(&mut self, id: RequestId, call: C) -> Asked<K> {
        if let Some(keys) = self.covered(&call) {
            return Asked::Covered(keys);
        }
        if let Some((waits, _)) = self
            .calls
            .waiting
            .iter()
            .find(|(_, waits)| waits.same(&call))
        {
            return Asked::WaitsAlready(*waits);
        }
        if self.calls.waiting.len() >= MOST_WAITING {
            return Asked::TooMany;
        }
        self.calls.waiting.push((id, call));
        Asked::Waits
    }

    /// The keys for `call`, where an answer already covers it.
    pub fn covered(&self, call: &C) -> Option<BTreeMap<String, K>> {
        let need = call.need();
        // The newest first: a person who answered again may have given
        // another key.
        let mut open = self.open.iter().rev().filter(|open| open.covers(&need));
        open.find_map(|open| {
            let key = |(placeholder, which): (&str, Which)| {
                let (_, key) = open.keys.iter().find(|(given, _)| *given == which)?;
                Some((placeholder.to_owned(), key.clone()))
            };
            call.secrets().map(key).collect()
        })
    }

    /// Whether what is open was given as the secret of this name, which the
    /// list may not have yet.
    pub fn knows(&self, name: &str) -> bool {
        let mut given = self.open.iter().flat_map(|open| &open.keys);
        given.any(|(_, key)| key.name() == name)
    }

    /// The person allows `id` with `given`, a key for each placeholder. What
    /// to do now: that call, and any other that waited and is covered too.
    pub fn allow(
        &mut self,
        id: RequestId,
        given: BTreeMap<String, K>,
    ) -> Result<Vec<Do<C, K>>, NotAllowed> {
        let at = self.at(id)?;
        let call = &self.calls.waiting[at].1;
        let mut keys = BTreeMap::new();
        let mut asked_for = BTreeMap::new();
        for (placeholder, which) in call.secrets() {
            let key = given.get(placeholder);
            let key = key.ok_or_else(|| NotAllowed::NoKey(placeholder.to_owned()))?;
            keys.insert(placeholder.to_owned(), key.clone());
            asked_for.insert(which, key.clone());
        }
        for key in keys.values() {
            let named = Which::Saved(key.name().to_owned());
            asked_for.entry(named).or_insert_with(|| key.clone());
        }
        // Used up here, before anything is done with it.
        let (_, call) = self.calls.waiting.remove(at);
        self.calls.doing.push((id, call.clone()));
        self.open_for(&call.need(), &asked_for, id);
        let mut all = vec![Do { id, call, keys }];
        let mut waiting = std::mem::take(&mut self.calls.waiting);
        waiting.retain(|(id, call)| {
            let Some(keys) = self.covered(call) else {
                return true;
            };
            let (id, call) = (*id, call.clone());
            self.calls.doing.push((id, call.clone()));
            all.push(Do { id, call, keys });
            false
        });
        self.calls.waiting = waiting;
        Ok(all)
    }

    fn open_for(&mut self, need: &Need, keys: &BTreeMap<Which, K>, id: RequestId) {
        let mut opens = |site: &String, queries: Option<String>| {
            self.open.push(Open {
                site: site.clone(),
                queries,
                keys: keys.clone().into_iter().collect(),
                by: id,
            });
        };
        match need {
            Need::Reads { site } => opens(site, None),
            Need::Queries { site, url } => opens(site, Some(url.clone())),
            Need::Changes { site, queries } => {
                opens(site, None);
                if let Some(url) = queries {
                    opens(site, Some(url.clone()));
                }
            }
            Need::Runs => {}
        }
    }

    /// The person says no to `id`.
    pub fn refuse(&mut self, id: RequestId) -> Result<C, NotAllowed> {
        let at = self.at(id)?;
        let (_, call) = self.calls.waiting.remove(at);
        self.calls.refused.push((id, call.clone()));
        Ok(call)
    }

    fn at(&self, id: RequestId) -> Result<usize, NotAllowed> {
        let at = self
            .calls
            .waiting
            .iter()
            .position(|(waits, _)| *waits == id);
        at.ok_or(NotAllowed::NotWaiting)
    }

    /// The agent was told what came of `id`.
    pub fn done(&mut self, id: RequestId) -> Option<C> {
        let Calls { doing, refused, .. } = &mut self.calls;
        [doing, refused].into_iter().find_map(|calls| {
            let at = calls.iter().position(|(over, _)| *over == id)?;
            Some(calls.remove(at).1)
        })
    }

    /// The website that `id` opened, with the keys it is read with.
    pub fn opened_by(&self, id: RequestId) -> Option<(&str, impl Iterator<Item = &K>)> {
        let open = self.open.iter().find(|open| open.by == id)?;
        Some((open.site.as_str(), open.keys.iter().map(|(_, key)| key)))
    }

    /// The person takes everything back: nothing is open and nothing waits.
    /// Answers what waited. What is being done goes on.
    pub fn take_back(&mut self) -> Vec<(RequestId, C)> {
        self.open.clear();
        std::mem::take(&mut self.calls.waiting)
    }

    /// The keys are gone, and what was being done with them is cut off, which
    /// is the answer.
    pub fn lose_keys(&mut self) -> Vec<(RequestId, C)> {
        self.open.clear();
        std::mem::take(&mut self.calls.doing)
    }

    /// Takes back what waits and isn't in `open`.
    pub fn keep_waiting(&mut self, open: impl Fn(&RequestId) -> bool) {
        self.calls.waiting.retain(|(id, _)| open(id));
    }

    /// The answered calls that what is open waits for the agent to be done
    /// with.
    pub fn awaited(&self) -> BTreeSet<RequestId> {
        self.open.iter().map(|open| open.by).collect()
    }

    /// The agent is done with what came of `id`: the turn it took that up in
    /// has ended.
    pub fn finished(&mut self, id: RequestId) {
        self.open.retain(|open| open.by != id);
    }

    /// The person stops it: nothing is open and nothing waits. What is being
    /// done goes on. Where the agent is `told`, which is once for all of them,
    /// the oldest that waited is refused.
    pub fn stop(&mut self, told: bool) {
        self.open.clear();
        let waited = std::mem::take(&mut self.calls.waiting);
        if told {
            self.calls.refused.extend(waited.into_iter().next());
        }
    }
}

#[cfg(test)]
mod tests;
