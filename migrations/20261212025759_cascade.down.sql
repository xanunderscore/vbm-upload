ALTER TABLE replay_territory DROP CONSTRAINT replay_fkey;
ALTER TABLE replay_territory ADD CONSTRAINT replay_territory_replay_id_fkey
    FOREIGN KEY (replay_id)
    REFERENCES replay (id);

ALTER TABLE replay_cfc DROP CONSTRAINT replay_fkey;
ALTER TABLE replay_cfc ADD CONSTRAINT replay_cfc_replay_id_fkey
    FOREIGN KEY (replay_id)
    REFERENCES replay (id);

ALTER TABLE replay_actor DROP CONSTRAINT replay_fkey;
ALTER TABLE replay_actor ADD CONSTRAINT replay_actor_replay_id_fkey
    FOREIGN KEY (replay_id)
    REFERENCES replay (id);
