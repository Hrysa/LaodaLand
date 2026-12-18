import '../../../../docs/design/universal-language-v2-ios/universal.css';
import { mount } from 'svelte';
import Chat from './features/chat/Chat.svelte';

mount(Chat, { target: document.getElementById('app') });
