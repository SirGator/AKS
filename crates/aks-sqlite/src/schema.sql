CREATE TABLE objects(namespace TEXT NOT NULL,id TEXT NOT NULL,revision INTEGER NOT NULL CHECK(revision>0),archived INTEGER NOT NULL CHECK(archived IN(0,1)),released INTEGER NOT NULL CHECK(released IN(0,1)),body TEXT NOT NULL,PRIMARY KEY(namespace,id));
CREATE INDEX objects_visible ON objects(namespace,archived,released,id);
CREATE TABLE revisions(namespace TEXT NOT NULL,id TEXT NOT NULL,revision INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(namespace,id,revision),FOREIGN KEY(namespace,id) REFERENCES objects(namespace,id));
CREATE TABLE events(seq INTEGER PRIMARY KEY AUTOINCREMENT,namespace TEXT NOT NULL,id TEXT NOT NULL UNIQUE,body TEXT NOT NULL);
CREATE INDEX events_namespace ON events(namespace,seq);
CREATE TABLE schemas(namespace TEXT NOT NULL,kind TEXT NOT NULL,version INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(namespace,kind,version));
CREATE TABLE spaces(namespace TEXT NOT NULL,id TEXT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(namespace,id));
PRAGMA user_version=1;
