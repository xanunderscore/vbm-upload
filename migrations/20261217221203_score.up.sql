alter table replay add column truncated boolean not null default false;
alter table replay_cfc add column score smallint not null default 0;
create index cfc_score on replay_cfc (score);
