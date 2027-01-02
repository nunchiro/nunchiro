import base from './playwright.config';

// The global setup compiles the core, which does not build on Linux. The web server stays: one spec opens its page through it.
export default { ...base, globalSetup: undefined };
