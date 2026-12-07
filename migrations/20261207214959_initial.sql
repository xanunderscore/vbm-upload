CREATE TABLE replay (
    id serial primary key,
    path varchar(512) not null
);

CREATE TABLE replay_territory (
    replay_id integer REFERENCES replay (id),
    territory integer,
    UNIQUE (replay_id, territory)
);

CREATE TABLE replay_cfc (
    replay_id integer REFERENCES replay (id),
    cfc integer,
    UNIQUE (replay_id, cfc)
);

CREATE TABLE replay_oid (
    replay_id integer REFERENCES replay (id),
    actor_oid integer,
    UNIQUE (replay_id, actor_oid)
);

CREATE TABLE replay_nameid (
    replay_id integer REFERENCES replay (id),
    actor_nameid integer,
    UNIQUE (replay_id, actor_nameid)
);
