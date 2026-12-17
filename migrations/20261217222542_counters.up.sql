create table counters (
    category char(10) not null,
    id integer not null,
    count integer not null default 0,
    UNIQUE(category, id)
);
