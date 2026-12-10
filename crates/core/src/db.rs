//! Nesting-safe transactions. `atomic(conn)` opens a SAVEPOINT, which works both on its own
//! (acting like BEGIN) and inside another one, so a function that must be all-or-nothing can
//! call another function that is too. Dropped without `commit()` = rolled back.

use std::ops::Deref;

use rusqlite::Connection;

pub(crate) struct Atomic<'c> {
    conn: &'c Connection,
    open: bool,
}

pub(crate) fn atomic(conn: &Connection) -> rusqlite::Result<Atomic<'_>> {
    conn.execute_batch("SAVEPOINT oms_atomic")?;
    Ok(Atomic { conn, open: true })
}

impl Atomic<'_> {
    pub(crate) fn commit(mut self) -> rusqlite::Result<()> {
        self.open = false;
        self.conn.execute_batch("RELEASE oms_atomic")
    }
}

impl Deref for Atomic<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Atomic<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self
                .conn
                .execute_batch("ROLLBACK TO oms_atomic; RELEASE oms_atomic");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nests_and_rolls_back() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t (x INTEGER)").unwrap();
        {
            let outer = atomic(&c).unwrap();
            outer.execute("INSERT INTO t VALUES (1)", []).unwrap();
            {
                let inner = atomic(&outer).unwrap();
                inner.execute("INSERT INTO t VALUES (2)", []).unwrap();
                inner.commit().unwrap();
            }
            {
                let failed = atomic(&outer).unwrap();
                failed.execute("INSERT INTO t VALUES (3)", []).unwrap();
                // dropped: rolled back
            }
            outer.commit().unwrap();
        }
        {
            let dropped = atomic(&c).unwrap();
            dropped.execute("INSERT INTO t VALUES (4)", []).unwrap();
        }
        let v: Vec<i64> = c
            .prepare("SELECT x FROM t ORDER BY x")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(v, vec![1, 2]);
        assert!(c.is_autocommit());
    }
}
