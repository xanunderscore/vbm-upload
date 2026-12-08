CREATE TABLE replay (
    id serial primary key,
    path varchar(48) not null unique,
    player_class smallint,
    player_level smallint
);

CREATE TABLE replay_territory (
    replay_id integer REFERENCES replay (id),
    territory integer
);

CREATE TABLE replay_cfc (
    replay_id integer REFERENCES replay (id),
    cfc integer
);

CREATE TABLE replay_actor (
    replay_id integer REFERENCES replay (id),
    oid integer,
    nameid integer
);
