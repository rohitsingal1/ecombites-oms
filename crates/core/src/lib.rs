//! ecombites OMS core. No UI, no networking.
//!
//! - [`money`]: amounts are integer paise, formatted the Indian way (1,00,000.00).
//! - [`crypto`]: app password → Argon2id → key slots wrapping a random master key.
//! - [`storage`]: SQLCipher database, migrations, safe-location checks.
//! - [`workspace`]: the data folder (`header.json` + encrypted `oms.db`).
//! - [`backup`]: encrypted `.ecbackup` files of the whole workspace and its channel keys.
//! - [`channels`]: the sales channels as data: keys, settings, fulfilment, setup guides.
//! - [`profiles`]: channel accounts and the masked hints of their credentials.
//! - [`catalog`]: your products, categories, GST groups, warehouses, listing mapping.
//! - [`forms`]: what the seller types (rupees, %, cm, dates) parsed and checked, no floats.
//! - [`rules`]: commission and shipping fee rules, and the expected-fee engine.
//! - [`ledger`]: the common ledger every channel writes into (orders, money, returns).
//! - [`recon`]: reconciliation problems and claims, written once for all channels.
//! - [`checklist`]: what is still to set up before reconciliation works.
//! - [`credentials`]: which secrets a profile has, format checks, masking.
//! - [`twofa`]: optional two-step login (authenticator app codes, recovery codes).
//! - [`logging`]: log setup that scrubs secrets from every line written.

pub mod autosync;
pub mod backup;
pub mod catalog;
pub mod channels;
pub mod checklist;
pub mod credentials;
pub mod crypto;
pub mod dashboard;
mod db;
pub mod forms;
pub mod ledger;
pub mod logging;
pub mod money;
pub mod orders;
pub mod profiles;
pub mod recon;
pub mod returns;
pub mod rules;
pub mod stock;
pub mod storage;
pub mod sync;
pub mod twofa;
pub mod update;
pub mod workspace;

pub use money::Paise;
