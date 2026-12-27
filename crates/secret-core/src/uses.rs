use std::collections::{BTreeMap, BTreeSet};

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

/// Something that takes keys.
pub trait Call: Clone {
    fn need(&self) -> Need;
    /// Whether `other` asks for exactly this, whenever it was asked and
    /// whatever reason it gives.
    fn same(&self, other: &Self) -> bool;
    /// The secrets it takes: what stands for each in the call, and what the
    /// agent calls it.
    fn secrets(&self) -> impl Iterator<Item = (&str, &str)>;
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
#[derive(Clone)]
struct Open<K> {
    site: String,
    /// GraphQL queries to this address; any read of the website where None.
    queries: Option<String>,
    /// By what the agent called each, in lower case.
    keys: BTreeMap<String, K>,
    /// Answered calls whose outcome the agent is not done with. It stays open
    /// for as long as there is one.
    before: BTreeSet<RequestId>,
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

/// What one agent asked for, and may do.
#[derive(Clone)]
pub struct Uses<C, K> {
    waiting: Vec<(RequestId, C)>,
    doing: Vec<(RequestId, C)>,
    open: Vec<Open<K>>,
}

impl<C, K> Default for Uses<C, K> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            doing: Vec::new(),
            open: Vec::new(),
        }
    }
}

impl<C: Call, K: Clone> Uses<C, K> {
    /// An agent's, as it was kept while nothing ran here: what waits, and what
    /// was being done as it was cut off.
    pub fn kept(waiting: Vec<(RequestId, C)>, doing: Vec<(RequestId, C)>) -> Self {
        Self {
            waiting,
            doing,
            ..Self::default()
        }
    }

    /// Those that wait for an answer, oldest first.
    pub fn waiting(&self) -> impl Iterator<Item = (&RequestId, &C)> {
        self.waiting.iter().map(|(id, call)| (id, call))
    }

    /// Those that were allowed after they waited, and are not done.
    pub fn doing(&self) -> impl Iterator<Item = (&RequestId, &C)> {
        self.doing.iter().map(|(id, call)| (id, call))
    }

    /// The websites it can read from, each with the keys it reads with.
    pub fn reading(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &K>)> {
        self.open
            .iter()
            .map(|open| (open.site.as_str(), open.keys.values()))
    }

    /// The agent asks for `call`, which is `id` if it has to wait.
    pub fn ask(&mut self, id: RequestId, call: C) -> Asked<K> {
        if let Some(keys) = self.covered(&call) {
            return Asked::Covered(keys);
        }
        if let Some((waits, _)) = self.waiting.iter().find(|(_, waits)| waits.same(&call)) {
            return Asked::WaitsAlready(*waits);
        }
        if self.waiting.len() >= MOST_WAITING {
            return Asked::TooMany;
        }
        self.waiting.push((id, call));
        Asked::Waits
    }

    /// The keys for `call`, where an answer already covers it.
    fn covered(&self, call: &C) -> Option<BTreeMap<String, K>> {
        let need = call.need();
        // The newest first: a person who answered again may have given
        // another key.
        let mut open = self.open.iter().rev().filter(|open| open.covers(&need));
        open.find_map(|open| {
            let key = |(placeholder, name): (&str, &str)| {
                let key = open.keys.get(&name.to_lowercase())?;
                Some((placeholder.to_owned(), key.clone()))
            };
            call.secrets().map(key).collect()
        })
    }

    /// The person allows `id` with `given`, a key for each placeholder. What
    /// to do now: that call, and any other that waited and is covered too.
    pub fn allow(
        &mut self,
        id: RequestId,
        given: BTreeMap<String, K>,
    ) -> Result<Vec<Do<C, K>>, NotAllowed> {
        let at = self.at(id)?;
        let call = &self.waiting[at].1;
        let mut keys = BTreeMap::new();
        let mut by_name = BTreeMap::new();
        for (placeholder, name) in call.secrets() {
            let key = given.get(placeholder);
            let key = key.ok_or_else(|| NotAllowed::NoKey(placeholder.to_owned()))?;
            keys.insert(placeholder.to_owned(), key.clone());
            by_name.insert(name.to_lowercase(), key.clone());
        }
        // Used up here, before anything is done with it.
        let (_, call) = self.waiting.remove(at);
        self.doing.push((id, call.clone()));
        self.open_for(&call.need(), &by_name, id);
        let mut all = vec![Do { id, call, keys }];
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.retain(|(id, call)| {
            let Some(keys) = self.covered(call) else {
                return true;
            };
            let (id, call) = (*id, call.clone());
            self.doing.push((id, call.clone()));
            for open in &mut self.open {
                if open.covers(&call.need()) {
                    open.before.insert(id);
                }
            }
            all.push(Do { id, call, keys });
            false
        });
        self.waiting = waiting;
        Ok(all)
    }

    fn open_for(&mut self, need: &Need, keys: &BTreeMap<String, K>, id: RequestId) {
        let mut opens = |site: &String, queries: Option<String>| {
            self.open.push(Open {
                site: site.clone(),
                queries,
                keys: keys.clone(),
                before: BTreeSet::from([id]),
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
        Ok(self.waiting.remove(at).1)
    }

    fn at(&self, id: RequestId) -> Result<usize, NotAllowed> {
        let at = self.waiting.iter().position(|(waits, _)| *waits == id);
        at.ok_or(NotAllowed::NotWaiting)
    }

    /// The agent was told what came of `id`.
    pub fn done(&mut self, id: RequestId) {
        self.doing.retain(|(doing, _)| *doing != id);
    }

    /// The answered calls that what is open waits for the agent to be done
    /// with.
    pub fn awaited(&self) -> BTreeSet<RequestId> {
        let awaited = self.open.iter().flat_map(|open| &open.before);
        awaited.copied().collect()
    }

    /// The agent is done with what came of `id`: the turn it took that up in
    /// has ended.
    pub fn finished(&mut self, id: RequestId) {
        for open in &mut self.open {
            open.before.remove(&id);
        }
        self.open.retain(|open| !open.before.is_empty());
    }

    /// The person stops it: nothing is open and nothing waits. What is being
    /// done goes on.
    pub fn stop(&mut self) {
        self.open.clear();
        self.waiting.clear();
    }

    /// Forgets every key, as before the machine sleeps.
    pub fn forget_keys(&mut self) {
        self.open.clear();
    }
}

#[cfg(test)]
mod tests;
