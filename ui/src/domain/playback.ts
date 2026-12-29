export type PlaybackOrder = "parts";

export interface PlaybackOpenInput {
  entryId: string;
  expectedSessionId: string;
  order?: PlaybackOrder | null;
}
