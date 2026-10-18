import { lazy, Suspense, type ComponentProps, type ComponentType } from "react";

/**
 * A component whose code is fetched the first time it is shown, each in its
 * own Suspense boundary so loading it blanks only itself, never the app.
 * Keeps panels that are opened now and then out of the bundle parsed at start.
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function lazyPanel<C extends ComponentType<any>>(load: () => Promise<{ default: C }>) {
  const Inner = lazy(load);
  return function LazyPanel(props: ComponentProps<C>) {
    return (
      <Suspense fallback={null}>
        <Inner {...props} />
      </Suspense>
    );
  };
}
