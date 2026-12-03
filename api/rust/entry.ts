import { engine, options } from "./engine";
import { createWorker } from "./worker";

export default createWorker(engine, options);
