import { requireNativeModule } from 'expo-modules-core';

type NotatnikCore = {
  execute(command: string): Promise<string>;
};

export async function execute(command: Record<string, unknown>): Promise<any> {
  const core = requireNativeModule<NotatnikCore>('NotatnikCore');
  const result = await core.execute(JSON.stringify(command));
  return JSON.parse(result);
}
