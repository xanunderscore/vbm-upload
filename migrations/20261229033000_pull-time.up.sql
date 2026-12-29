-- null means the replay was uploaded before pull times were measured, the cleanup task fills those in
alter table replay_cfc add column pull_time integer;
