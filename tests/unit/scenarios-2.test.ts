import { registerShard } from '../support/scenario-check.ts';
// Shard 2 of 4 over SCENARIO_CATALOGUE (see tests/support/scenario-check.ts); its report is
// test-results/scenarios-b.json. Which scenarios a shard holds moves as the catalogue grows.
registerShard(import.meta.url);
