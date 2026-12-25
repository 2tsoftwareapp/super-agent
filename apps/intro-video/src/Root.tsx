import { Composition } from "remotion";
import { Intro, INTRO_DURATION } from "./Intro";

export const Root = () => (
  <Composition id="Intro" component={Intro} defaultProps={{ silent: false }} durationInFrames={INTRO_DURATION} fps={30} width={1920} height={1080} />
);
