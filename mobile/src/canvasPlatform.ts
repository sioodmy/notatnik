import { Platform } from 'react-native';

// Split View and Stage Manager change the window size, not the device capability.
export const canEditCanvas = Platform.OS === 'ios' && Platform.isPad;
