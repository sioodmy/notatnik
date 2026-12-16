import { useEffect, useState, type ReactNode } from 'react';
import { Image, View, type ImageStyle, type StyleProp } from 'react-native';
import { useFeedImage } from './feeds';
import { useUI } from './ui';

export function FeedImage({
  url,
  privateNote,
  style,
  resizeMode = 'cover',
  fallback,
}: {
  url?: string | null;
  privateNote: boolean;
  style: StyleProp<ImageStyle>;
  resizeMode?: 'cover' | 'contain';
  fallback?: ReactNode;
}) {
  const { c } = useUI();
  const [failed, setFailed] = useState<string>();
  const uri = useFeedImage(url, privateNote);
  useEffect(() => setFailed(undefined), [url]);
  if (!uri || failed === uri) {
    if (fallback) return <>{fallback}</>;
    return <View style={[style, { backgroundColor: c.wash }]} />;
  }
  return <Image
    source={{ uri }}
    resizeMode={resizeMode}
    onError={() => setFailed(uri)}
    style={[style, { backgroundColor: c.wash }]}
  />;
}
