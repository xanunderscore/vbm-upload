create table counters (
    category char(10) not null,
    id integer not null,
    count integer not null default 0,
    UNIQUE(category, id)
);

insert into counters (category, id, count)
    (select 'tt', territory, count(*) as count
    from replay_territory
    group by territory);

insert into counters (category, id, count)
    (select 'cfc', cfc, count(*) as count
    from replay_cfc
    group by cfc);

insert into counters (category, id, count)
    (select 'name', nameid, count(*) as count
    from replay_actor
    group by nameid);
