//! Transactional SQLite adapter. All writes serialize within a process; SQLite
//! BEGIN IMMEDIATE and revision comparisons protect against other connections.
use aks_core::ports::Store;
use aks_domain::*;
use rusqlite::{params,Connection,OptionalExtension,Transaction,TransactionBehavior};
use serde::{de::DeserializeOwned,Serialize};
use std::{path::Path,sync::{Mutex,MutexGuard},time::Duration};

pub mod maintenance;

const SCHEMA_VERSION: i64 = 3;

pub struct SqliteStore { conn: Mutex<Connection> }
fn db<T>(r:rusqlite::Result<T>)->Result<T>{r.map_err(|_|Error::Internal)}
fn encode<T:Serialize>(v:&T)->Result<String>{serde_json::to_string(v).map_err(|_|Error::Internal)}
fn decode<T:DeserializeOwned>(v:&str)->Result<T>{serde_json::from_str(v).map_err(|_|Error::Internal)}
fn revision(n:u64)->Result<i64>{i64::try_from(n).map_err(|_|Error::Limit)}
fn insert_result(r:rusqlite::Result<usize>)->Result<()> {match r{Ok(_)=>Ok(()),Err(rusqlite::Error::SqliteFailure(e,_)) if e.code==rusqlite::ErrorCode::ConstraintViolation=>Err(Error::Conflict),Err(_)=>Err(Error::Internal)}}
impl SqliteStore {
    pub fn open(path:impl AsRef<Path>)->Result<Self>{Self::init(db(Connection::open(path))?)}
    pub fn memory()->Result<Self>{Self::init(db(Connection::open_in_memory())?)}
    fn init(mut conn:Connection)->Result<Self>{
        db(conn.busy_timeout(Duration::from_secs(5)))?;
        db(conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;"))?;
        let tx=db(conn.transaction_with_behavior(TransactionBehavior::Immediate))?;
        let version:i64=db(tx.query_row("PRAGMA user_version",[],|r|r.get(0)))?;
        if version>SCHEMA_VERSION{return Err(Error::Unavailable);}
        if version==0 {db(tx.execute_batch(include_str!("schema.sql")))?;}
        if version<2 {db(tx.execute_batch(include_str!("schema_v2.sql")))?;}
        if version<3 {db(tx.execute_batch(include_str!("schema_v3.sql")))?;}
        db(tx.commit())?;Ok(Self{conn:Mutex::new(conn)})
    }
    fn lock(&self)->Result<MutexGuard<'_,Connection>>{self.conn.lock().map_err(|_|Error::Internal)}
}
fn current(tx:&Transaction<'_>,ns:&str,id:Id)->Result<Option<i64>>{db(tx.query_row("SELECT revision FROM objects WHERE namespace=?1 AND id=?2",params![ns,id.to_string()],|r|r.get(0)).optional())}
fn append(tx:&Transaction<'_>,e:&Event)->Result<()> {db(tx.execute("INSERT INTO events(namespace,id,body) VALUES(?1,?2,?3)",params![e.namespace,e.id.to_string(),encode(e)?]))?;Ok(())}
fn rows<T:DeserializeOwned>(conn:&Connection,sql:&str,args:impl rusqlite::Params)->Result<Vec<T>>{
    let mut stmt=db(conn.prepare(sql))?;let mut rows=db(stmt.query(args))?;let mut out=vec![];
    while let Some(row)=db(rows.next())?{let body:String=db(row.get(0))?;out.push(decode(&body)?);}Ok(out)
}
impl Store for SqliteStore {
    fn get(&self,ns:&str,id:Id)->Result<Snapshot>{
        let c=self.lock()?;let body:Option<String>=db(c.query_row("SELECT body FROM objects WHERE namespace=?1 AND id=?2",params![ns,id.to_string()],|r|r.get(0)).optional())?;decode(&body.ok_or(Error::NotFound)?)
    }
    fn get_artifact(&self, ns: &str, id: Id) -> Result<Snapshot> {
        let c = self.lock()?;
        let body: Option<String> = db(c.query_row(
            "SELECT body FROM objects WHERE namespace=?1 AND artifact_id=?2 AND archived=0 AND released=1",
            params![ns, id.to_string()],
            |row| row.get(0),
        ).optional())?;
        decode(&body.ok_or(Error::NotFound)?)
    }
    fn scan_page(
        &self,
        ns: &str,
        rep: Representation,
        after: Option<Id>,
        limit: usize,
    ) -> Result<Vec<Snapshot>> {
        let c = self.lock()?;
        let sql = match rep {
            Representation::Raw => "SELECT body FROM objects WHERE namespace=?1 AND archived=0 AND id>?2 ORDER BY id LIMIT ?3",
            Representation::Projection => "SELECT body FROM objects WHERE namespace=?1 AND archived=0 AND released=1 AND id>?2 ORDER BY id LIMIT ?3",
        };
        let after = after.map(|id| id.to_string()).unwrap_or_default();
        rows(&c, sql, params![ns, after, revision(limit as u64)?])
    }
    fn recent(
        &self,
        ns: &str,
        rep: Representation,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Snapshot>> {
        let c = self.lock()?;
        let sql = match rep {
            Representation::Raw => "SELECT body FROM objects WHERE namespace=?1 AND archived=0 ORDER BY updated_at DESC,id LIMIT ?2 OFFSET ?3",
            Representation::Projection => "SELECT body FROM objects WHERE namespace=?1 AND archived=0 AND released=1 ORDER BY updated_at DESC,id LIMIT ?2 OFFSET ?3",
        };
        rows(
            &c,
            sql,
            params![ns, revision(limit as u64)?, revision(offset as u64)?],
        )
    }
    fn recent_artifacts(&self, ns: &str, limit: usize, offset: usize) -> Result<Vec<Snapshot>> {
        let c = self.lock()?;
        rows(
            &c,
            "SELECT body FROM objects WHERE namespace=?1 AND archived=0 AND released=1 ORDER BY artifact_updated_at DESC,artifact_id LIMIT ?2 OFFSET ?3",
            params![ns, revision(limit as u64)?, revision(offset as u64)?],
        )
    }
    fn commit(&self,previous:Option<u64>,next:&Snapshot,deps:&[(Id,u64)],e:&Event)->Result<()> {
        let o=&next.object;let ns=&o.namespace;let id=o.id.to_string();let rev=revision(o.revision)?;
        if e.namespace!=*ns||e.object_id!=Some(o.id)||e.revision!=Some(o.revision){return Err(Error::Invalid("event mismatch".into()));}
        let mut c=self.lock()?;let tx=db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;
        if current(&tx,ns,o.id)?!=previous.map(revision).transpose()?{return Err(Error::Conflict);}
        if o.revision!=previous.unwrap_or(0).checked_add(1).ok_or(Error::Limit)?{return Err(Error::Conflict);}
        for (dep,r) in deps {if current(&tx,ns,*dep)?!=Some(revision(*r)?){return Err(Error::Conflict);}}
        let body=encode(next)?;
        db(tx.execute("INSERT INTO objects(namespace,id,revision,archived,released,body) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(namespace,id) DO UPDATE SET revision=excluded.revision,archived=excluded.archived,released=excluded.released,body=excluded.body",params![ns,id,rev,o.archived as i64,next.projection.is_some() as i64,body]))?;
        db(tx.execute("INSERT INTO revisions(namespace,id,revision,body) VALUES(?1,?2,?3,?4)",params![ns,id,rev,body]))?;
        append(&tx,e)?;db(tx.commit())?;Ok(())
    }
    fn history(&self,ns:&str,id:Id,r:u64)->Result<Snapshot>{let c=self.lock()?;let body:Option<String>=db(c.query_row("SELECT body FROM revisions WHERE namespace=?1 AND id=?2 AND revision=?3",params![ns,id.to_string(),revision(r)?],|row|row.get(0)).optional())?;decode(&body.ok_or(Error::NotFound)?)}
    fn events(&self,ns:&str,limit:usize)->Result<Vec<Event>>{let c=self.lock()?;rows(&c,"SELECT body FROM events WHERE namespace=?1 ORDER BY seq DESC LIMIT ?2",params![ns,limit.min(100) as i64])}
    fn archived(&self, ns: &str, limit: usize, offset: usize) -> Result<Vec<Snapshot>> {
        let c = self.lock()?;
        rows(
            &c,
            "SELECT body FROM objects WHERE namespace=?1 AND archived=1 ORDER BY id LIMIT ?2 OFFSET ?3",
            params![ns, limit.clamp(1, 100) as i64, revision(offset as u64)?],
        )
    }
    fn revisions(&self,ns:&str,id:Id,before:Option<u64>,limit:usize)->Result<Vec<RevisionInfo>>{
        let c=self.lock()?;let snapshots:Vec<Snapshot>=rows(&c,"SELECT body FROM revisions WHERE namespace=?1 AND id=?2 AND (?3 IS NULL OR revision<?3) ORDER BY revision DESC LIMIT ?4",params![ns,id.to_string(),before.map(revision).transpose()?,limit.clamp(1,100) as i64])?;
        Ok(snapshots.into_iter().map(|s|RevisionInfo{revision:s.object.revision,updated_at:s.object.updated_at,archived:s.object.archived}).collect())
    }
    fn events_after(&self,ns:&str,after:u64,limit:usize)->Result<Vec<SequencedEvent>>{
        let c=self.lock()?;let mut stmt=db(c.prepare("SELECT seq,body FROM events WHERE namespace=?1 AND seq>?2 ORDER BY seq LIMIT ?3"))?;
        let mut rows=db(stmt.query(params![ns,revision(after)?,limit.clamp(1,100) as i64]))?;let mut out=vec![];
        while let Some(row)=db(rows.next())?{let seq:i64=db(row.get(0))?;let body:String=db(row.get(1))?;out.push(SequencedEvent{sequence:u64::try_from(seq).map_err(|_|Error::Internal)?,event:decode(&body)?});}Ok(out)
    }
    fn schemas(&self,ns:&str)->Result<Vec<Schema>>{let c=self.lock()?;rows(&c,"SELECT body FROM schemas WHERE namespace=?1 ORDER BY kind,version",params![ns])}
    fn register_schema(&self,ns:&str,s:&Schema,e:&Event)->Result<()>{let mut c=self.lock()?;let tx=db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;insert_result(tx.execute("INSERT INTO schemas(namespace,kind,version,body) VALUES(?1,?2,?3,?4)",params![ns,s.kind,s.version,encode(s)?]))?;append(&tx,e)?;db(tx.commit())?;Ok(())}
    fn spaces(&self,ns:&str)->Result<Vec<Space>>{let c=self.lock()?;rows(&c,"SELECT body FROM spaces WHERE namespace=?1 ORDER BY id",params![ns])}
    fn register_space(&self,ns:&str,s:&Space,e:&Event)->Result<()>{let mut c=self.lock()?;let tx=db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;let count:i64=db(tx.query_row("SELECT count(*) FROM spaces WHERE namespace=?1",params![ns],|r|r.get(0)))?;if count>=7{return Err(Error::Limit);}insert_result(tx.execute("INSERT INTO spaces(namespace,id,body) VALUES(?1,?2,?3)",params![ns,s.id,encode(s)?]))?;append(&tx,e)?;db(tx.commit())?;Ok(())}
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn migrates_v1_and_orders_exact_and_fractional_timestamps() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("schema.sql")).unwrap();
        let exact = Id::from_u128(1);
        let fractional = Id::from_u128(2);
        for (id, updated_at) in [
            (exact, "2026-01-01T00:00:00Z"),
            (fractional, "2026-01-01T00:00:00.001Z"),
        ] {
            let body = json!({
                "object": {
                    "id": id, "namespace": "legacy", "revision": 1, "kind": "note",
                    "schema_version": 1, "title": "Original", "content": "Legacy content",
                    "metadata": {}, "sensitivity": "restricted", "evidence": [],
                    "created_at": updated_at, "updated_at": updated_at, "archived": false
                },
                "vectors": [], "projection": null, "relations": []
            }).to_string();
            conn.execute(
                "INSERT INTO objects(namespace,id,revision,archived,released,body) VALUES('legacy',?1,1,0,0,?2)",
                params![id.to_string(), body],
            ).unwrap();
            conn.execute(
                "INSERT INTO revisions(namespace,id,revision,body) VALUES('legacy',?1,1,?2)",
                params![id.to_string(), body],
            ).unwrap();
        }

        let store = SqliteStore::init(conn).unwrap();
        let recent = store.recent("legacy", Representation::Raw, 2, 0).unwrap();
        assert_eq!([recent[0].object.id, recent[1].object.id], [fractional, exact]);
        assert_eq!(store.history("legacy", exact, 1).unwrap().object.content, "Legacy content");
        assert!(store.recent("legacy", Representation::Projection, 2, 0).unwrap().is_empty());
    }

    #[test]
    fn migrates_a_live_v2_projection_in_place() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("schema.sql")).unwrap();
        conn.execute_batch(include_str!("schema_v2.sql")).unwrap();
        let id = Id::new_v4();
        let approved_at = "2026-01-01T00:00:00Z";
        let body = json!({
            "object": {
                "id": id, "namespace": "legacy", "revision": 7, "kind": "note",
                "schema_version": 1, "title": "Original", "content": "Legacy content",
                "metadata": {}, "sensitivity": "restricted", "evidence": [],
                "created_at": approved_at, "updated_at": approved_at, "archived": false
            },
            "projection": {
                "object_id": id, "source_revision": 7, "title": "Released",
                "summary": "Legacy projection", "approved_by": "owner", "approved_at": approved_at,
            },
            "vectors": [], "relations": []
        })
        .to_string();
        conn.execute(
            "INSERT INTO objects(namespace,id,revision,archived,released,body) VALUES('legacy',?1,7,0,1,?2)",
            params![id.to_string(), body],
        ).unwrap();
        conn.execute(
            "INSERT INTO revisions(namespace,id,revision,body) VALUES('legacy',?1,7,?2)",
            params![id.to_string(), body],
        )
        .unwrap();

        let store = SqliteStore::init(conn).unwrap();
        let snapshot = store.get("legacy", id).unwrap();
        assert_eq!(snapshot.object.revision, 7);
        assert_eq!(snapshot.object.content, "Legacy content");
        let release = snapshot.projection.unwrap().release.unwrap();
        assert_ne!(release.id, id);
        assert_eq!(release.revision, 1);
        assert!(release.migrated);
        assert_eq!(
            store.get_artifact("legacy", release.id).unwrap().object.id,
            id
        );
        assert_eq!(
            store.recent_artifacts("legacy", 1, 0).unwrap()[0].object.id,
            id
        );
        assert!(matches!(
            store.get_artifact("legacy", id),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            store.get_artifact("other", release.id),
            Err(Error::NotFound)
        ));
        assert_eq!(
            store
                .history("legacy", id, 7)
                .unwrap()
                .projection
                .unwrap()
                .release
                .unwrap()
                .id,
            release.id
        );
    }
}
