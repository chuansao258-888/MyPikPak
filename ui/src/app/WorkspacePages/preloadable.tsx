import { lazy, useState, type ComponentType } from "react";

export interface PreloadableModule<Module> {
  load: () => Promise<Module>;
  getResolved: () => Module | undefined;
}

export function createPreloadableModule<Module>(loadModule: () => Promise<Module>): PreloadableModule<Module> {
  let promise: Promise<Module> | undefined;
  let resolved: Module | undefined;
  return {
    load: () => {
      promise ??= loadModule().then((module) => {
        resolved = module;
        return module;
      }, (error: unknown) => {
        promise = undefined; // a failed chunk load may be retried on the next navigation
        throw error;
      });
      return promise;
    },
    getResolved: () => resolved,
  };
}

export function preloadableLazy<Module, Props extends object>(
  module: PreloadableModule<Module>,
  select: (value: Module) => ComponentType<Props>,
): ComponentType<Props> {
  const LazyComponent = lazy(async () => ({ default: select(await module.load()) }));

  function PreloadableComponent(props: Props) {
    const [resolvedComponent] = useState(() => {
      const value = module.getResolved();
      return value === undefined ? null : select(value);
    });
    const Component = resolvedComponent ?? LazyComponent;
    return <Component {...props} />;
  }

  PreloadableComponent.displayName = "PreloadableLazy";
  return PreloadableComponent;
}
