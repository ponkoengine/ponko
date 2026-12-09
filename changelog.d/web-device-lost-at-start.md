### Fixed

- Web: a WebGPU device lost after the engine chose WebGPU but before startup finished is now the startup's error (`on_startup`/`onPonkoStartup` get it, kind `Unsupported`, and the page says the device was lost "during startup"), as a WebGL2 context lost then is; before, setup ran on the dead device, startup reported success, and the page said the device was lost "while the game was running".
