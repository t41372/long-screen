import { registerShard } from '../support/scenario-check.ts';
// Shard 4 of 4 over SCENARIO_CATALOGUE (see tests/support/scenario-check.ts); its report is
// test-results/scenarios-d.json. Which scenarios a shard holds moves as the catalogue grows.
registerShard(import.meta.url);
