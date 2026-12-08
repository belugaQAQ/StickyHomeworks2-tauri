import { createApp } from "vue";
import App from "./App.vue";
import { router } from "./router";
import "./m3e";
import "./styles/base.css";
import { installGlobalErrorHandlers } from "./services/logging";
import { initFrontendSentry } from "./services/sentry";

installGlobalErrorHandlers();

const app = createApp(App);
initFrontendSentry(app);

app.use(router);
app.mount("#app");
