//! What this host knows of its providers' accounts, and what its own agents
//! and those in the sandboxes it controls used on each: kept by quarter of an
//! hour, agent, account and model.
//!
//! An agent's use is filed in the transaction that commits the journal
//! frames it was written on, with the cursor past them, so each counts once
//! whatever stops the daemon. None of it is an agent's: deleting one, or
//! retention taking it, leaves what it used, filed under what it was called.
//! A sandbox says what its agents used while it is awake, and that stays here
//! once it is gone.

use std::collections::HashMap;

use prost::Message as _;
use rusqlite::{OptionalExtension as _, params};
use wire::{FollowActivityResponse, Limits, ProviderAccount, UsageReport};

use crate::rows::Rows;
use crate::sqlite::Sqlite;
use crate::{AgentRow, StoreError};

/// What activity is kept by, in ms: a quarter of an hour, which every time
/// zone's hours and days start on.
pub const STRETCH_MS: i64 = 15 * 60_000;

/// How long activity is kept.
pub const KEPT_MS: i64 = 90 * 24 * 3_600_000;

/// Activity written where some is held is added to it.
const ADDED: &str = "ON CONFLICT DO UPDATE SET \
     input = input + excluded.input, cache_read = cache_read + excluded.cache_read, \
     cache_write = cache_write + excluded.cache_write, output = output + excluded.output, \
     reasoning = reasoning + excluded.reasoning, work_ms = work_ms + excluded.work_ms, \
     cost_micros = cost_micros + excluded.cost_micros";

/// One account as the host holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub key: Vec<u8>,
    /// The provider's id.
    pub provider: String,
    pub account: ProviderAccount,
    pub limits: Option<Limits>,
    /// The provider is signed in to it on this host.
    pub current: bool,
}

/// What one agent used on one account with one model in one of the
/// stretches asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Used {
    /// The index of the stretch's first edge.
    pub stretch: usize,
    /// The sandbox the agent ran in; None for one of this host's own.
    pub sandbox: Option<Vec<u8>>,
    pub account: Vec<u8>,
    pub agent: Vec<u8>,
    /// Empty on the row that holds only the time worked.
    pub model: String,
    pub input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub work_ms: u64,
    /// The provider's own word on what it cost, in millionths of a dollar;
    /// None where it gave none for any of it.
    pub cost_micros: Option<u64>,
}

/// An agent activity is filed under.
#[derive(Clone, Debug, PartialEq)]
pub struct UsedBy {
    pub agent: Vec<u8>,
    pub provider: String,
    /// What people read it as: as it stands, or as it stood when it was
    /// deleted.
    pub name: String,
    /// `Checkout.remote`, else the folder it was started in.
    pub repository: String,
    /// The sandbox it ran in; None for one of this host's own.
    pub sandbox: Option<Vec<u8>>,
    pub deleted: bool,
}

impl Sqlite {
    /// What `provider` is signed in to on this host now, as it answered when
    /// asked; None when it is signed out, or does not say. What its agents
    /// used before it first said is on the account it now names.
    pub fn signed_in_to(
        &mut self,
        provider: &str,
        account: Option<&ProviderAccount>,
        limits: Option<&Limits>,
    ) -> Result<(), StoreError> {
        self.write(|rows| {
            let key = account.map(|account| account.key(provider, rows.own_host));
            rows.conn
                .prepare_cached("UPDATE accounts SET current = (key IS ?2) WHERE provider = ?1")?
                .execute(params![provider, key])?;
            if let (Some(key), Some(account)) = (key, account) {
                heard(rows, &key, provider, account, limits, true)?;
                named(rows, &key, provider, account)?;
            }
            Ok(())
        })
    }

    /// Every account held, by provider and key.
    pub fn accounts(&self) -> Result<Vec<Account>, StoreError> {
        self.read(|rows| {
            let mut read = rows.conn.prepare_cached(
                "SELECT key, provider, account, limits, current FROM accounts \
                 ORDER BY provider, key",
            )?;
            let held = read.query_map([], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                    row.get::<_, Option<Vec<u8>>>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })?;
            held.map(|row| {
                let (key, provider, account, limits, current) = row?;
                Ok(Account {
                    key,
                    provider,
                    account: decoded(&account)?,
                    limits: limits.as_deref().map(decoded).transpose()?,
                    current,
                })
            })
            .collect()
        })
    }

    /// Every token used on each account since `since_ms`, by key: by this
    /// host's own agents, or by those in sandboxes.
    pub fn tokens_since(
        &self,
        since_ms: i64,
        in_sandboxes: bool,
    ) -> Result<HashMap<Vec<u8>, u64>, StoreError> {
        self.read(|rows| {
            let held = match in_sandboxes {
                true => "sandbox_activity",
                false => "activity",
            };
            let mut read = rows.conn.prepare_cached(&format!(
                "SELECT account, SUM(input + cache_read + cache_write + output) FROM {held} \
                 WHERE stretch >= ?1 GROUP BY account",
            ))?;
            let rows = read.query_map([stretch(since_ms)], |row| {
                Ok((row.get(0)?, row.get::<_, i64>(1)? as u64))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// When the newest quarter of an hour that something of `sandbox`'s is
    /// held of began.
    pub fn heard_of_sandbox(&self, sandbox: &[u8]) -> Result<Option<i64>, StoreError> {
        self.read(|rows| {
            let newest: Option<i64> = rows
                .conn
                .prepare_cached("SELECT MAX(stretch) FROM sandbox_activity WHERE sandbox = ?1")?
                .query_row([sandbox], |row| row.get(0))?;
            Ok(newest.map(|stretch| stretch * STRETCH_MS))
        })
    }

    /// Keeps what `sandbox` says its agents used, in place of what is held of
    /// it of the same time.
    pub fn keep_sandbox_activity(
        &mut self,
        sandbox: &[u8],
        said: &FollowActivityResponse,
    ) -> Result<(), StoreError> {
        self.write(|rows| {
            let from = stretch(said.from_ms);
            rows.conn
                .prepare_cached(
                    "DELETE FROM sandbox_activity WHERE sandbox = ?1 AND stretch >= ?2",
                )?
                .execute(params![sandbox, from])?;
            // What this host knows of an account is its own to say.
            let mut account = rows.conn.prepare_cached(
                "INSERT INTO accounts (key, provider, account, current) VALUES (?1, ?2, ?3, 0) \
                 ON CONFLICT DO NOTHING",
            )?;
            let mut keys = HashMap::new();
            for of in &said.accounts {
                let whose = of.account.clone().unwrap_or_default();
                let key = whose.key_in_sandboxes(&of.provider);
                account.execute(params![key, of.provider, whose.encode_to_vec()])?;
                keys.insert(&of.key, key);
            }
            let mut agent = rows.conn.prepare_cached(
                "INSERT INTO sandbox_activity_agents \
                 (sandbox, agent_id, provider, name, repository) \
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET \
                 name = excluded.name, repository = excluded.repository",
            )?;
            for of in &said.agents {
                agent.execute(params![
                    sandbox,
                    of.agent_id,
                    of.provider,
                    of.name,
                    of.repository
                ])?;
            }
            let mut add = rows.conn.prepare_cached(&format!(
                "INSERT INTO sandbox_activity (sandbox, stretch, agent_id, account, model, input, \
                 cache_read, cache_write, output, reasoning, work_ms, cost_micros) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) {ADDED}"
            ))?;
            for row in &said.rows {
                let agent = said.agents.get(row.agent as usize);
                let (Some(agent), Some(key)) = (agent, keys.get(&row.account_key)) else {
                    return Err(StoreError::Corrupt("a row of nobody's".into()));
                };
                add.execute(params![
                    sandbox,
                    from + i64::from(row.bucket),
                    agent.agent_id,
                    key,
                    row.model,
                    row.input_tokens as i64,
                    row.cache_read_tokens as i64,
                    row.cache_write_tokens as i64,
                    row.output_tokens as i64,
                    row.reasoning_tokens as i64,
                    row.work_ms as i64,
                    row.cost_micros.map(|cost| cost as i64),
                ])?;
            }
            Ok(())
        })
    }

    /// What this host's agents and its sandboxes' used between each two of
    /// `edges_ms`, which rise, and the agents that did.
    pub fn activity(&self, edges_ms: &[i64]) -> Result<(Vec<Used>, Vec<UsedBy>), StoreError> {
        let (Some(first), Some(last)) = (edges_ms.first(), edges_ms.last()) else {
            return Ok(Default::default());
        };
        self.read(|rows| {
            let mut read = rows.conn.prepare_cached(
                "SELECT stretch, account, agent_id, model, input, cache_read, cache_write, \
                 output, reasoning, work_ms, cost_micros, NULL FROM activity \
                 WHERE stretch >= ?1 AND stretch < ?2 UNION ALL \
                 SELECT stretch, account, agent_id, model, input, cache_read, cache_write, \
                 output, reasoning, work_ms, cost_micros, sandbox FROM sandbox_activity \
                 WHERE stretch >= ?1 AND stretch < ?2",
            )?;
            let mut held = read.query([stretch(*first), stretch(*last)])?;
            let mut summed: HashMap<_, Used> = HashMap::new();
            while let Some(row) = held.next()? {
                let at_ms = row.get::<_, i64>(0)? * STRETCH_MS;
                let within = edges_ms
                    .partition_point(|edge| *edge <= at_ms)
                    .saturating_sub(1);
                let count = |at: usize| row.get::<_, i64>(at).map(|count| count as u64);
                let (account, agent): (Vec<u8>, Vec<u8>) = (row.get(1)?, row.get(2)?);
                let model: String = row.get(3)?;
                let sandbox: Option<Vec<u8>> = row.get(11)?;
                let cost = row.get::<_, Option<i64>>(10)?.map(|cost| cost as u64);
                let sum = summed
                    .entry((
                        within,
                        sandbox.clone(),
                        account.clone(),
                        agent.clone(),
                        model.clone(),
                    ))
                    .or_insert_with(|| Used {
                        stretch: within,
                        sandbox,
                        account,
                        agent,
                        model,
                        cost_micros: Some(0),
                        ..Used::default()
                    });
                sum.input_tokens += count(4)?;
                sum.cache_read_tokens += count(5)?;
                sum.cache_write_tokens += count(6)?;
                sum.output_tokens += count(7)?;
                sum.reasoning_tokens += count(8)?;
                sum.work_ms += count(9)?;
                sum.cost_micros = sum.cost_micros.zip(cost).map(|(sum, cost)| sum + cost);
            }
            let mut used: Vec<Used> = summed.into_values().collect();
            used.sort_by(|a, b| {
                (a.stretch, &a.sandbox, &a.agent, &a.account, &a.model)
                    .cmp(&(b.stretch, &b.sandbox, &b.agent, &b.account, &b.model))
            });
            let of = |used: &'_ Used| (used.sandbox.clone(), used.agent.clone());
            let mut agents: Vec<_> = used.iter().map(of).collect();
            agents.sort();
            agents.dedup();
            let agents = agents
                .into_iter()
                .map(|(sandbox, agent)| used_by(rows, sandbox, agent))
                .collect::<Result<Vec<_>, StoreError>>()?;
            Ok((used, agents.into_iter().flatten().collect()))
        })
    }

    /// Forgets activity older than [`KEPT_MS`], the agents none is filed
    /// under any more, and the accounts no provider is signed in to that
    /// nothing was used on since.
    pub fn forget_old_activity(&mut self, now_ms: i64) -> Result<(), StoreError> {
        self.write(|rows| {
            let mut gone = 0;
            for held in ["activity", "sandbox_activity"] {
                gone += rows
                    .conn
                    .prepare_cached(&format!("DELETE FROM {held} WHERE stretch < ?1"))?
                    .execute([stretch(now_ms - KEPT_MS)])?;
            }
            if gone > 0 {
                rows.conn.execute_batch(
                    "DELETE FROM activity_agents WHERE agent_id NOT IN \
                       (SELECT agent_id FROM activity);
                     DELETE FROM sandbox_activity_agents WHERE (sandbox, agent_id) NOT IN \
                       (SELECT sandbox, agent_id FROM sandbox_activity);
                     DELETE FROM accounts WHERE NOT current \
                       AND key NOT IN (SELECT account FROM activity) \
                       AND key NOT IN (SELECT account FROM sandbox_activity);",
                )?;
            }
            Ok(())
        })
    }

    /// What each paired host last said its providers offer, encoded, by
    /// host.
    pub fn host_providers(&self) -> Result<HashMap<Vec<u8>, Vec<u8>>, StoreError> {
        self.read(|rows| {
            let mut read = rows
                .conn
                .prepare_cached("SELECT host_id, providers FROM host_providers")?;
            let rows = read.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Keeps what the paired host `host` said its providers offer.
    pub fn put_host_providers(&mut self, host: &[u8], providers: &[u8]) -> Result<(), StoreError> {
        self.write(|rows| {
            rows.conn
                .prepare_cached(
                    "INSERT INTO host_providers (host_id, providers) VALUES (?1, ?2) \
                     ON CONFLICT (host_id) DO UPDATE SET providers = excluded.providers",
                )?
                .execute(params![host, providers])?;
            Ok(())
        })
    }
}

fn stretch(at_ms: i64) -> i64 {
    at_ms.div_euclid(STRETCH_MS)
}

fn decoded<M: prost::Message + Default>(bytes: &[u8]) -> Result<M, StoreError> {
    M::decode(bytes).map_err(|error| StoreError::Corrupt(error.to_string()))
}

/// Files what one committed step said of `agent`'s account.
pub(crate) fn file(
    rows: &Rows<'_>,
    agent: &AgentRow,
    said: &UsageReport,
) -> Result<(), StoreError> {
    let provider = agent.provider.as_str();
    // A provider that does not name the account to its agents works on the
    // one it is signed in to.
    let account = match &said.account {
        Some(account) => {
            let key = account.key(provider, rows.own_host);
            heard(rows, &key, provider, account, said.limits.as_ref(), false)?;
            key
        }
        None => {
            let signed_in = rows
                .conn
                .prepare_cached(
                    "SELECT key, account FROM accounts WHERE provider = ?1 AND current",
                )?
                .query_row([provider], |row| {
                    Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
                })
                .optional()?;
            let (key, account) = match signed_in {
                Some((key, account)) => (key, decoded(&account)?),
                None => {
                    let unnamed = ProviderAccount::default();
                    (unnamed.key(provider, rows.own_host), unnamed)
                }
            };
            heard(rows, &key, provider, &account, said.limits.as_ref(), false)?;
            key
        }
    };
    if said.spent.is_empty() && said.work_ms == 0 {
        return Ok(());
    }
    let checkout = agent
        .status
        .git
        .as_ref()
        .and_then(|git| git.checkout.as_ref());
    let repository = checkout
        .and_then(|checkout| checkout.remote.as_ref())
        .unwrap_or(&agent.folder);
    rows.conn
        .prepare_cached(
            "INSERT INTO activity_agents (agent_id, provider, name, repository) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT (agent_id) DO UPDATE SET \
             name = excluded.name, repository = excluded.repository",
        )?
        .execute(params![
            agent.agent.agent,
            provider,
            agent.title.as_ref().unwrap_or(&agent.name),
            repository
        ])?;
    let mut add = rows.conn.prepare_cached(&format!(
        "INSERT INTO activity (stretch, agent_id, account, model, input, cache_read, \
         cache_write, output, reasoning, work_ms, cost_micros) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) {ADDED}"
    ))?;
    let at = stretch(said.at_ms);
    let agent = &agent.agent.agent;
    for spent in &said.spent {
        add.execute(params![
            at,
            agent,
            account,
            spent.model,
            spent.input_tokens as i64,
            spent.cache_read_tokens as i64,
            spent.cache_write_tokens as i64,
            spent.output_tokens as i64,
            spent.reasoning_tokens as i64,
            0,
            spent.cost_micros.map(|cost| cost as i64),
        ])?;
    }
    if said.work_ms > 0 {
        let worked = said.work_ms as i64;
        let nothing = None::<i64>;
        add.execute(params![
            at, agent, account, "", 0, 0, 0, 0, 0, worked, nothing
        ])?;
    }
    Ok(())
}

/// What was filed before the provider said whose it was is `account`'s, and
/// the account nobody could name is no more.
fn named(
    rows: &Rows<'_>,
    key: &[u8],
    provider: &str,
    account: &ProviderAccount,
) -> Result<(), StoreError> {
    let unnamed = ProviderAccount::default().key(provider, rows.own_host);
    if key == unnamed {
        return Ok(());
    }
    let limits = rows
        .conn
        .prepare_cached("DELETE FROM accounts WHERE key = ?1 RETURNING limits")?
        .query_row([&unnamed], |row| row.get::<_, Option<Vec<u8>>>(0))
        .optional()?;
    let Some(limits) = limits else {
        return Ok(());
    };
    let limits: Option<Limits> = limits.as_deref().map(decoded).transpose()?;
    heard(rows, key, provider, account, limits.as_ref(), true)?;
    rows.conn
        .prepare_cached(&format!(
            "INSERT INTO activity (stretch, agent_id, account, model, input, cache_read, \
             cache_write, output, reasoning, work_ms, cost_micros) \
             SELECT stretch, agent_id, ?1, model, input, cache_read, \
             cache_write, output, reasoning, work_ms, cost_micros \
             FROM activity WHERE account = ?2 {ADDED}"
        ))?
        .execute(params![key, unnamed])?;
    rows.conn
        .prepare_cached("DELETE FROM activity WHERE account = ?1")?
        .execute([&unnamed])?;
    Ok(())
}

/// Keeps what was heard of an account: who it is as last said, and its
/// limits, the newest word on each window.
fn heard(
    rows: &Rows<'_>,
    key: &[u8],
    provider: &str,
    account: &ProviderAccount,
    limits: Option<&Limits>,
    current: bool,
) -> Result<(), StoreError> {
    let held = rows
        .conn
        .prepare_cached("SELECT limits FROM accounts WHERE key = ?1")?
        .query_row([key], |row| row.get::<_, Option<Vec<u8>>>(0))
        .optional()?
        .flatten();
    let mut merged: Option<Limits> = held.as_deref().map(decoded).transpose()?;
    if let Some(read) = limits {
        merged.get_or_insert_default().absorb(read);
    }
    rows.conn
        .prepare_cached(
            "INSERT INTO accounts (key, provider, account, limits, current) \
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (key) DO UPDATE SET \
             account = excluded.account, limits = excluded.limits, \
             current = current OR excluded.current",
        )?
        .execute(params![
            key,
            provider,
            account.encode_to_vec(),
            merged.map(|limits| limits.encode_to_vec()),
            current
        ])?;
    Ok(())
}

/// The agent as it stands, else as it stood when it was deleted.
fn used_by(
    rows: &Rows<'_>,
    sandbox: Option<Vec<u8>>,
    agent: Vec<u8>,
) -> Result<Option<UsedBy>, StoreError> {
    let (held, host) = match &sandbox {
        Some(sandbox) => (
            "(SELECT * FROM sandbox_activity_agents WHERE sandbox = ?2)",
            &**sandbox,
        ),
        None => ("activity_agents", rows.own_host),
    };
    Ok(rows
        .conn
        .prepare_cached(&format!(
            "SELECT used.provider, coalesce(agents.title, agents.name, used.name), \
             used.repository, agents.agent_id IS NULL FROM {held} AS used \
             LEFT JOIN agents ON agents.agent_id = used.agent_id AND agents.origin_host = ?2 \
             WHERE used.agent_id = ?1",
        ))?
        .query_row(params![agent, host], |row| {
            Ok(UsedBy {
                provider: row.get(0)?,
                name: row.get(1)?,
                repository: row.get(2)?,
                deleted: row.get(3)?,
                sandbox: sandbox.clone(),
                agent: agent.clone(),
            })
        })
        .optional()?)
}
